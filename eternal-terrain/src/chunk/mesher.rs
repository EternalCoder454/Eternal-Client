use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use pomme_block::BlockState;

use super::block_lighter::{self, LightLevels, LightSource, VertexLight};
// Eternal: overlay and emissive quads over connected-texture faces.
mod ctm_extras;
mod uniform_tints; // Eternal: single-biome tint fast path
use eternal_bake::model::{
    CardinalLighting, Direction, direction_from_positions, face_positions, face_uvs,
};
use eternal_bake::render_assets::{BlockRenderView, ModelSeed, OwnedBlockRenderView, Tint};
use eternal_resources::resource_id;
use eternal_world::block::{
    BlockStateData, BlockStateTable, BlockTags, FaceCover, FaceMask, FluidKind, FluidModel,
    MeshKind, fluid_flow,
};
use eternal_world::chunk;
use eternal_world::chunk::{ChunkRing, ChunkStore, ColumnExtra, MIN_RING_SIDE, SectionBlocks};
use eternal_world::position::ChunkPos;

use super::occlusion_graph::{VisibilitySet, compute_visibility};
use crate::chunk::atlas::{AtlasRegion, AtlasUVMap};

#[derive(Copy, Clone)]
struct TerrainVertex {
    position: [f32; 3],
    /// Sprite-local UV where 1.0 spans one full sprite.
    sprite_uv: [f32; 2],
    /// `AtlasRegion::sprite`, resolved to a rectangle in the fragment shader.
    sprite: u16,
    /// The quad's face, as [`face_code`] packs it.
    face: u16,
    light: VertexLight,
    /// The quad's tint, as [`pack_tint_shifted`] packs it.
    tint: u32,
    /// The block state the quad is of, or for a fluid's quad its legacy
    /// block (`fluid_block`, a `water` or `lava` state, which only fluid
    /// quads take): a shader pack looks its `mc_Entity` up by it
    /// (the shader pack's `PackBlockIds`).
    block: u16,
}

include!("packing_consts.rs");

/// A terrain vertex as the mesher packs it (20 bytes), before [`PackedQuad`]
/// stores its quad's shared fields once. One format for vanilla and shader
/// packs alike (Eternal, 2026-12-15: turning a pack on or off, or switching
/// packs, meshes nothing again). `uv` packs the sprite-local UV as two
/// [`TERRAIN_UV_BITS`]-bit fixed-point axes, u low and v above it, and sky
/// light in its top byte. `sprite` indexes the atlas's rectangle buffer, which
/// the shader resolves the UV inside, avoiding atlas-boundary rounding.
/// `light_tint` is block light, then the unshaded RGB tint; `shade` the
/// ambient occlusion and face shade, which vanilla multiplies into the tint
/// and a pack reads apart (Iris's `separateAo` and `oldLighting`); `block` the
/// block state a pack's `mc_Entity` is looked up by.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PackedVertex {
    pub pos: [u16; 3],
    pub sprite: u16,
    pub uv: u32,
    pub light_tint: [u8; 4],
    pub shade: [u8; 2],
    pub block: u16,
}

/// The block states the vertex's 16-bit id holds (26.4 has 35,723).
pub const MAX_BLOCK_STATES: usize = 1 << 16;

/// Eternal (2026-12-16): the terrain GPU format, one record per quad, 56
/// bytes (14 words) where four [`PackedVertex`]es took 80. What a quad's
/// corners share is stored once:
///
/// - `record[0]`: `sprite` (face in its top bits) | `block << 16`;
/// - `record[1]`: the tint's red, green, blue, then the face shade;
/// - `corners[k]`: `pos.x | pos.y << 16`, then `pos.z | block light << 16 |
///   ambient occlusion << 24`, then `uv` (sky light in its top byte).
///
/// The vertex shaders read it from a storage buffer by `gl_VertexIndex`
/// (quad `>> 2`, corner `& 3`); a mesh is whole quads, so every arena offset
/// is a multiple of four vertices. Decoding gives back the exact
/// [`PackedVertex`] values (`mesh_hash` checks it).
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PackedQuad {
    pub record: [u32; 2],
    pub corners: [[u32; 3]; 4],
}

/// [`PackedQuad`]'s size in 32-bit words.
pub const QUAD_WORDS: usize = 14;
const _: () = assert!(size_of::<PackedQuad>() == QUAD_WORDS * 4);

impl PackedQuad {
    fn pack(v: &[PackedVertex; 4]) -> Self {
        let first = &v[0];
        debug_assert!(
            v.iter().all(|c| c.sprite == first.sprite
                && c.block == first.block
                && c.light_tint[1..] == first.light_tint[1..]
                && c.shade[1] == first.shade[1]),
            "a quad's corners differ in what the quad record holds"
        );
        let [_, r, g, b] = first.light_tint;
        Self {
            record: [
                u32::from(first.sprite) | u32::from(first.block) << 16,
                u32::from_le_bytes([r, g, b, first.shade[1]]),
            ],
            corners: v.each_ref().map(|c| {
                [
                    u32::from(c.pos[0]) | u32::from(c.pos[1]) << 16,
                    u32::from(c.pos[2])
                        | u32::from(c.light_tint[0]) << 16
                        | u32::from(c.shade[0]) << 24,
                    c.uv,
                ]
            }),
        }
    }

    /// Corner `k` as the vertex it was packed from.
    pub fn vertex(&self, k: usize) -> PackedVertex {
        let [a, b, uv] = self.corners[k];
        let [r, g, bl, face] = self.record[1].to_le_bytes();
        PackedVertex {
            pos: [a as u16, (a >> 16) as u16, b as u16],
            sprite: self.record[0] as u16,
            uv,
            light_tint: [(b >> 16) as u8, r, g, bl],
            shade: [(b >> 24) as u8, face],
            block: (self.record[0] >> 16) as u16,
        }
    }
}

/// A mesh's quads.
pub struct TerrainVertices(Vec<PackedQuad>);

impl TerrainVertices {
    fn pack(vertices: &[TerrainVertex]) -> Self {
        debug_assert!(vertices.len().is_multiple_of(4), "a mesh is whole quads");
        Self(
            vertices
                .as_chunks::<4>()
                .0
                .iter()
                .map(|quad| PackedQuad::pack(&quad.each_ref().map(pack_vertex)))
                .collect(),
        )
    }

    /// Vertices, four a quad: the unit arenas are allocated in.
    pub fn len(&self) -> usize {
        self.0.len() * 4
    }

    pub fn bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.0)
    }

    /// The vertices decoded, four a quad.
    #[cfg(any(test, feature = "cpu-bench"))]
    pub fn vertices(&self) -> Vec<PackedVertex> {
        self.0
            .iter()
            .flat_map(|q| (0..4).map(|k| q.vertex(k)))
            .collect()
    }
}

impl PackedVertex {
    /// The sprite-local UV in `TERRAIN_UV_FIXED_SCALE` units.
    #[cfg(any(test, feature = "cpu-bench"))]
    pub fn sprite_uv_fixed(&self) -> [u16; 2] {
        const MASK: u32 = (1 << TERRAIN_UV_BITS) - 1;
        [
            (self.uv & MASK) as u16,
            (self.uv >> TERRAIN_UV_BITS & MASK) as u16,
        ]
    }
}

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ChunkAABB {
    pub min: [f32; 4],
    pub max: [f32; 4],
}

use eternal_core::util::unorm_to_u16;

fn quantize_coord(local: f32) -> u16 {
    unorm_to_u16((local + POS_BIAS) / POS_RANGE)
}

fn pack_sprite_uv(x: f32) -> u32 {
    (x.clamp(0.0, 1.0) * TERRAIN_UV_FIXED_SCALE + 0.5) as u32
}

fn pack_vertex(v: &TerrainVertex) -> PackedVertex {
    let unorm8 = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let [_, r, g, b] = v.tint.to_le_bytes();
    PackedVertex {
        pos: [
            quantize_coord(v.position[0]),
            quantize_coord(v.position[1]),
            quantize_coord(v.position[2]),
        ],
        sprite: v.sprite | v.face << SPRITE_BITS,
        uv: pack_sprite_uv(v.sprite_uv[0])
            | pack_sprite_uv(v.sprite_uv[1]) << TERRAIN_UV_BITS
            | u32::from(v.light.sky) << 24,
        light_tint: [v.light.block, r, g, b],
        shade: [unorm8(v.light.ao), unorm8(v.light.face)],
        block: v.block,
    }
}

/// A quad's face for [`PackedVertex::sprite`]'s top bits: `Direction` + 1,
/// or 0 for none.
fn face_code(face: Option<Direction>) -> u16 {
    face.map_or(0, |dir| dir as u16 + 1)
}

fn section_aabb(verts: &[TerrainVertex]) -> ChunkAABB {
    let mut mn = [f32::MAX; 3];
    let mut mx = [f32::MIN; 3];
    for v in verts {
        for k in 0..3 {
            mn[k] = mn[k].min(v.position[k]);
            mx[k] = mx[k].max(v.position[k]);
        }
    }
    ChunkAABB {
        min: [mn[0], mn[1], mn[2], 0.0],
        max: [mx[0], mx[1], mx[2], 0.0],
    }
}

pub fn pack_light_tint(light: f32, tint: u32) -> u32 {
    let l = (light.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    pack_light_byte_tint(l as u8, tint)
}

/// [`pack_light_tint`] for a light already rounded to its byte (a baked
/// quad's `shade_light`).
pub fn pack_light_byte_tint(light: u8, tint: u32) -> u32 {
    u32::from(light) | (tint & 0xFFFFFF00)
}

pub const fn pack_tint_shifted(rgb: [f32; 3]) -> u32 {
    const fn channel(v: f32) -> u32 {
        let c = (v * 255.0 + 0.5) as i32;
        if c < 0 {
            0
        } else if c > 255 {
            255
        } else {
            c as u32
        }
    }
    (channel(rgb[0]) << 8) | (channel(rgb[1]) << 16) | (channel(rgb[2]) << 24)
}

pub const PACKED_WHITE_SHIFTED: u32 = pack_tint_shifted([1.0, 1.0, 1.0]);

/// One 16³ section's geometry. Indices are section-local (0-based into
/// `vertices`) so each section can be uploaded as a self-contained draw with
/// its own tight AABB, giving per-section cull granularity instead of
/// per-column.
pub struct SectionMesh {
    /// 0-based section index from the column's min_y; stable identity for
    /// per-section upload/replace.
    pub section_index: i32,
    /// Vertices already quantized against the section origin in the worker, so
    /// upload is a plain memcpy.
    pub vertices: TerrainVertices,
    /// Section-local bounds of the un-quantized vertex positions, for
    /// culling (rebase via the section origin).
    pub aabb: ChunkAABB,
    /// Eternal: the vertices hold whole quads in draw order, solid then
    /// cutout then translucent, four to a quad, so the shared quad index
    /// buffer draws them (Sodium's `SharedQuadIndexBuffer`): a layer's
    /// indices are six per quad, counted here rather than stored.
    ///
    /// Solid then cutout indices, the opaque passes'.
    pub opaque_index_count: u32,
    /// Leading opaque indices that belong to the solid (no-discard) pass;
    /// the rest are cutout (discard) geometry.
    pub solid_index_count: u32,
    /// Translucent indices, after the opaque ones, drawn in a separate
    /// blended pass.
    pub translucent_index_count: u32,
    /// Eternal: the solid then cutout quads per facing, as
    /// [`super::face_groups::pack`] packs them; each layer's quads are
    /// sorted to match.
    pub faces: [u32; 6],
    /// Eternal: the section-local box around the translucent quads, which
    /// [`super::translucent_sort`] watches the camera against.
    pub translucent_bounds: Option<[[f32; 3]; 2]>,
}

impl SectionMesh {
    /// Quads in `vertices`, which the shared index buffer must reach.
    pub fn quads(&self) -> u32 {
        (self.vertices.len() / 4) as u32
    }
}

/// [`linear_quads_into`] into a new buffer.
#[cfg(test)]
fn linear_quads(vertices: &[TerrainVertex], layers: [&[u32]; 3]) -> Vec<TerrainVertex> {
    let mut out = Vec::new();
    linear_quads_into(&mut out, vertices, layers);
    out
}

/// Eternal: `layers`' quads' vertices into `out` (cleared first, so a sink
/// reuses one buffer), in order, each quad's four laid out so
/// [`super::quad_indices`]' pattern `0 1 2 2 3 0` draws its two triangles
/// as its indices `a b c c d a` did. Every quad the mesher emits has that
/// shape, the diagonal flip included (it starts one vertex on).
fn linear_quads_into(
    out: &mut Vec<TerrainVertex>,
    vertices: &[TerrainVertex],
    layers: [&[u32]; 3],
) {
    out.clear();
    out.reserve(layers.iter().map(|l| l.len()).sum::<usize>() / 6 * 4);
    for quad in layers.into_iter().flat_map(|l| l.as_chunks::<6>().0) {
        debug_assert!(
            quad[3] == quad[2] && quad[5] == quad[0],
            "a quad indexed {quad:?}, not a b c c d a"
        );
        out.extend([quad[0], quad[1], quad[2], quad[4]].map(|i| vertices[i as usize]));
    }
}

/// Per-section meshing accumulator: one shared vertex pool plus separate
/// solid, cutout, and translucent index lists. Finalized into a
/// [`SectionMesh`] with solid and cutout concatenated solid-first;
/// translucent stays separate for the blended pass.
#[derive(Default)]
struct MeshSink {
    vertices: Vec<TerrainVertex>,
    solid: Vec<u32>,
    cutout: Vec<u32>,
    translucent: Vec<u32>,
    /// Eternal: the finished section's quads in draw order, kept between
    /// sections for its capacity.
    linear: Vec<TerrainVertex>,
    /// Eternal: the block being meshed goes in the solid pass whatever its
    /// sprite (Fast leaves).
    force_solid: bool,
    /// Eternal: the leaves sprites' opaque copies, which a forced-solid face
    /// draws with ([`AtlasUVMap::solid_variants`]).
    solid_variants: Arc<HashMap<u16, AtlasRegion>>,
}

impl MeshSink {
    /// The finished section, sized exactly, with cutout indices after solid
    /// (recording the split), the section-local AABB from the float positions
    /// and the vertices quantized so upload is a plain memcpy; `None` if it
    /// drew nothing. Leaves the sink empty for the next section.
    ///
    /// Eternal: the translucent quads sort far to near from `camera`
    /// (section-local), as vanilla's `SectionCompiler` sorts them.
    fn finish(&mut self, section_index: i32, camera: [f32; 3]) -> Option<SectionMesh> {
        let section = (!self.solid.is_empty()
            || !self.cutout.is_empty()
            || !self.translucent.is_empty())
        .then(|| {
            let vertices = &self.vertices;
            let position = |i: u32| vertices[i as usize].position;
            let solid_faces = super::face_groups::sort(position, &mut self.solid);
            let cutout_faces = super::face_groups::sort(position, &mut self.cutout);
            let translucent_bounds =
                super::translucent_sort::sort_far_to_near(position, &mut self.translucent, camera);
            linear_quads_into(
                &mut self.linear,
                &self.vertices,
                [&self.solid[..], &self.cutout[..], &self.translucent[..]],
            );
            let quads = &self.linear;
            SectionMesh {
                section_index,
                vertices: TerrainVertices::pack(quads),
                aabb: section_aabb(quads),
                opaque_index_count: (self.solid.len() + self.cutout.len()) as u32,
                solid_index_count: self.solid.len() as u32,
                translucent_index_count: self.translucent.len() as u32,
                faces: super::face_groups::pack(solid_faces, cutout_faces),
                translucent_bounds,
            }
        });
        self.vertices.clear();
        self.solid.clear();
        self.cutout.clear();
        self.translucent.clear();
        section
    }

    /// The vertex pool and the index list a face with `region`'s sprite goes
    /// in (`ChunkSectionLayer.byTransparency`): a partly transparent texel
    /// makes it translucent, else a clear one cutout, else solid.
    // TODO: vanilla reads the transparency of the quad's UV area
    // (`FaceBakery`), not the whole sprite's.
    /// Eternal: the sprite a face with `region` draws with: a Fast leaves
    /// face's opaque copy.
    fn sprite_for(&self, region: AtlasRegion) -> AtlasRegion {
        if self.force_solid && !region.opaque {
            self.solid_variants
                .get(&region.sprite)
                .copied()
                .unwrap_or(region)
        } else {
            region
        }
    }

    fn layer_for(&mut self, region: AtlasRegion) -> (&mut Vec<TerrainVertex>, &mut Vec<u32>) {
        let indices = if region.translucent && !self.force_solid {
            &mut self.translucent
        } else if region.opaque || self.force_solid {
            &mut self.solid
        } else {
            &mut self.cutout
        };
        (&mut self.vertices, indices)
    }
}

/// One moving block's terrain mesh, from [`MeshDispatcher::mesh_moving_block`].
pub struct MovingBlockMesh {
    pub vertices: TerrainVertices,
    pub solid: Vec<u32>,
    pub cutout: Vec<u32>,
    pub translucent: Vec<u32>,
}

pub struct ChunkMeshData {
    pub pos: ChunkPos,
    /// Which load of `pos` this was meshed for (see `MeshColumns`);
    /// 0 for the synchronous edit path, which uploads directly.
    pub incarnation: u64,
    /// World Y of section index 0, so the buffer can derive each section's
    /// origin (`min_y + section_index * 16`) for vertex quantization.
    pub min_y: i32,
    /// Non-empty meshed sections (each tagged with its `section_index`).
    pub sections: Vec<SectionMesh>,
    /// The section-index range this job (re)meshed. Upload replaces exactly
    /// these indices: any index in the range with no `SectionMesh` is now
    /// empty and its slice is freed. `0..section_count` for a whole-column
    /// (re)mesh.
    pub replaced: std::ops::Range<i32>,
    /// The column generation this mesh was asked for (see `MeshColumns`); its
    /// dirty sections clear only if no newer generation has been marked since.
    pub content_gen: u64,
    /// Globally monotonic stamp assigned at enqueue. The buffer keeps the
    /// highest epoch uploaded per section and rejects any older upload, so an
    /// in-flight bulk mesh can never clobber a section a newer edit already
    /// uploaded (the edit always enqueues a higher epoch after its write).
    pub upload_epoch: u64,
    /// Eternal: the camera the translucent quads were sorted from.
    pub sorted_for: glam::DVec3,
    /// Per-section cave-cull visibility, one entry per index in `replaced`
    /// (including now-empty sections, which connect all faces).
    pub visibility: Vec<(i32, VisibilitySet)>,
    /// Latency stamps for edit remeshes (diagnostic); `None` for bulk loads.
    /// Also the drain's edit-vs-bulk discriminator, so it stays edit-only.
    pub timing: Option<RemeshTiming>,
    /// Worker-side stamps, set for every job: time spent waiting in the mesh
    /// queue and time spent meshing. Aggregated by the chunk-load benchmark.
    pub queue_ms: f32,
    pub mesh_ms: f32,
}

pub struct RemeshTiming {
    pub enqueued_at: std::time::Instant,
    pub started_at: std::time::Instant,
    pub meshed_at: std::time::Instant,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum GrassColorModifier {
    #[default]
    None,
    DarkForest,
    Swamp,
}

#[derive(Clone, Copy, Debug)]
pub struct BiomeClimate {
    pub temperature: f32,
    pub downfall: f32,
    pub grass_color_override: Option<[f32; 3]>,
    pub grass_color_modifier: GrassColorModifier,
    pub foliage_color_override: Option<[f32; 3]>,
    pub dry_foliage_color_override: Option<[f32; 3]>,
    pub water_color: [f32; 3],
}

impl Default for BiomeClimate {
    fn default() -> Self {
        Self {
            temperature: 0.8,
            downfall: 0.4,
            grass_color_override: None,
            grass_color_modifier: GrassColorModifier::None,
            foliage_color_override: None,
            dry_foliage_color_override: None,
            water_color: int_to_rgb(0x3F76E4),
        }
    }
}

pub fn tint_sample_y(
    tint: Tint,
    state: BlockState,
    y: i32,
    block_state_table: BlockStateTable,
) -> i32 {
    if tint == Tint::DoubleGrass
        && block_state_table
            .block_state_data(state)
            .properties()
            .get("half")
            == Some("upper")
    {
        y - 1
    } else {
        y
    }
}

fn tint_color(
    tint: Tint,
    snapshot: &ChunkStoreSnapshot,
    state: BlockState,
    x: i32,
    y: i32,
    z: i32,
) -> u32 {
    let sample_y = tint_sample_y(tint, state, y, snapshot.block_state_table);
    let color = match tint {
        Tint::None => return PACKED_WHITE_SHIFTED,
        Tint::Grass | Tint::DoubleGrass => snapshot.grass_tint(x, sample_y, z),
        Tint::Foliage => snapshot.foliage_tint(x, sample_y, z),
        Tint::DryFoliage => snapshot.dry_foliage_tint(x, sample_y, z),
        Tint::Water => snapshot.water_tint(x, sample_y, z),
        Tint::Constant(color) => int_to_rgb(color.get() as i32),
        Tint::Redstone => snapshot
            .block_state_table
            .block_state_data(state)
            .redstone_wire_rgb(),
        Tint::Stem => snapshot
            .block_state_table
            .block_state_data(state)
            .stem_rgb(),
    };
    pack_tint_shifted(color)
}

/// Bound on un-drained bulk results: past this, workers block on send (back-
/// pressure) rather than piling finished meshes — and their pooled buffers —
/// into an unbounded queue, which would starve the buffer pool. Also the
/// bound on drained ones still waiting for room in a frame's upload.
const MAX_PENDING_RESULTS: usize = 256;

// Eternal: in eternal-bake with the model baking (2026-12-15 crate split).
pub use eternal_bake::colormap::Colormap;

pub fn grass_color(climate: &BiomeClimate, colormap: &Colormap, x: i32, z: i32) -> [f32; 3] {
    let base = climate
        .grass_color_override
        .unwrap_or_else(|| colormap.lookup(climate.temperature, climate.downfall));
    apply_grass_modifier(climate.grass_color_modifier, base, x, z)
}

pub fn foliage_color(climate: &BiomeClimate, colormap: &Colormap) -> [f32; 3] {
    climate
        .foliage_color_override
        .unwrap_or_else(|| colormap.lookup(climate.temperature, climate.downfall))
}

pub fn dry_foliage_color(climate: &BiomeClimate, colormap: &Colormap) -> [f32; 3] {
    climate
        .dry_foliage_color_override
        .unwrap_or_else(|| colormap.lookup(climate.temperature, climate.downfall))
}

// Eternal: the biome-blend radius is Video Settings' Biome Blend
// (`mesh_options::biome_blend`), averaged as `ClientLevel.calculateBlockTint`
// averages its integer channels.

pub fn blend_color(x: i32, z: i32, color_at: impl FnMut(i32, i32) -> [f32; 3]) -> [f32; 3] {
    // Eternal: Video Settings' Biome Blend.
    blend_color_with_radius(x, z, super::mesh_options::biome_blend(), color_at)
}

fn blend_color_with_radius(
    x: i32,
    z: i32,
    radius: i32,
    mut color_at: impl FnMut(i32, i32) -> [f32; 3],
) -> [f32; 3] {
    let radius = radius.max(0);
    let count = ((radius * 2 + 1) * (radius * 2 + 1)) as u32;
    let mut sum = [0_u32; 3];
    for dz in -radius..=radius {
        for dx in -radius..=radius {
            let color = color_at(x + dx, z + dz);
            for (total, channel) in sum.iter_mut().zip(color) {
                *total += u32::from(to_u8(channel));
            }
        }
    }
    sum.map(|total| (total / count) as f32 / 255.0)
}

fn apply_grass_modifier(modifier: GrassColorModifier, base: [f32; 3], x: i32, z: i32) -> [f32; 3] {
    match modifier {
        GrassColorModifier::None => base,
        GrassColorModifier::DarkForest => {
            let r = ((to_u8(base[0]) & 0xFE) as u32 + 0x28) >> 1;
            let g = ((to_u8(base[1]) & 0xFE) as u32 + 0x34) >> 1;
            let b = ((to_u8(base[2]) & 0xFE) as u32 + 0x0A) >> 1;
            [
                r.min(255) as f32 / 255.0,
                g.min(255) as f32 / 255.0,
                b.min(255) as f32 / 255.0,
            ]
        }
        GrassColorModifier::Swamp => {
            use std::sync::LazyLock;
            static BIOME_NOISE: LazyLock<SimplexNoise> =
                LazyLock::new(SimplexNoise::new_biome_info);
            let noise = BIOME_NOISE.value_2d(x as f64 * 0.0225, z as f64 * 0.0225);
            if noise < -0.1 {
                [
                    0x4C as f32 / 255.0,
                    0x76 as f32 / 255.0,
                    0x3C as f32 / 255.0,
                ]
            } else {
                [
                    0x6A as f32 / 255.0,
                    0x70 as f32 / 255.0,
                    0x39 as f32 / 255.0,
                ]
            }
        }
    }
}

/// `(f * 255.0).round() as u8`, without the libm call `round` compiles to.
fn to_u8(f: f32) -> u8 {
    let scaled = f * 255.0;
    let whole = scaled as i32;
    whole
        .saturating_add(i32::from(scaled - whole as f32 >= 0.5))
        .clamp(0, 255) as u8
}

struct SimplexNoise {
    perm: [u8; 256],
}

const GRADIENT: [[i32; 3]; 16] = [
    [1, 1, 0],
    [-1, 1, 0],
    [1, -1, 0],
    [-1, -1, 0],
    [1, 0, 1],
    [-1, 0, 1],
    [1, 0, -1],
    [-1, 0, -1],
    [0, 1, 1],
    [0, -1, 1],
    [0, 1, -1],
    [0, -1, -1],
    [1, 1, 0],
    [0, -1, 1],
    [-1, 1, 0],
    [0, -1, -1],
];

impl SimplexNoise {
    fn new_biome_info() -> Self {
        let mut rng = JavaRng::new(2345);
        // Vanilla draws its x, y and z offsets first. Its 2D `getValue`
        // never reads them, but the draws keep the permutation the same.
        for _ in 0..3 {
            rng.next_double();
        }
        let mut perm = [0u8; 256];
        for (i, p) in perm.iter_mut().enumerate() {
            *p = i as u8;
        }
        for i in 0..256 {
            let j = rng.next_int((256 - i) as i32) as usize + i;
            perm.swap(i, j);
        }
        Self { perm }
    }

    fn p(&self, i: i32) -> i32 {
        self.perm[(i & 0xFF) as usize] as i32
    }

    fn value_2d(&self, x: f64, y: f64) -> f64 {
        let sqrt3: f64 = 3.0_f64.sqrt();
        let f2 = 0.5 * (sqrt3 - 1.0);
        let g2 = (3.0 - sqrt3) / 6.0;

        let s = (x + y) * f2;
        let i = (x + s).floor() as i32;
        let j = (y + s).floor() as i32;
        let t = (i + j) as f64 * g2;
        let x0 = x - (i as f64 - t);
        let y0 = y - (j as f64 - t);

        let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };

        let x1 = x0 - i1 as f64 + g2;
        let y1 = y0 - j1 as f64 + g2;
        let x2 = x0 - 1.0 + 2.0 * g2;
        let y2 = y0 - 1.0 + 2.0 * g2;

        let gi0 = (self.p(i + self.p(j)) % 12) as usize;
        let gi1 = (self.p(i + i1 + self.p(j + j1)) % 12) as usize;
        let gi2 = (self.p(i + 1 + self.p(j + 1)) % 12) as usize;

        let n0 = corner_noise(gi0, x0, y0, 0.0, 0.5);
        let n1 = corner_noise(gi1, x1, y1, 0.0, 0.5);
        let n2 = corner_noise(gi2, x2, y2, 0.0, 0.5);

        70.0 * (n0 + n1 + n2)
    }
}

fn corner_noise(gi: usize, x: f64, y: f64, z: f64, falloff: f64) -> f64 {
    let t = falloff - x * x - y * y - z * z;
    if t < 0.0 {
        0.0
    } else {
        let t2 = t * t;
        let g = &GRADIENT[gi];
        t2 * t2 * (g[0] as f64 * x + g[1] as f64 * y + g[2] as f64 * z)
    }
}

struct JavaRng {
    seed: i64,
}

impl JavaRng {
    fn new(seed: i64) -> Self {
        Self {
            seed: (seed ^ 0x5DEECE66D) & ((1i64 << 48) - 1),
        }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(0x5DEECE66D).wrapping_add(0xB)) & ((1i64 << 48) - 1);
        (self.seed >> (48 - bits)) as i32
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        if bound & (bound - 1) == 0 {
            return ((bound as i64 * self.next(31) as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let val = bits % bound;
            if bits - val + (bound - 1) >= 0 {
                return val;
            }
        }
    }

    fn next_double(&mut self) -> f64 {
        let hi = self.next(26) as i64;
        let lo = self.next(27) as i64;
        ((hi << 27) + lo) as f64 / ((1i64 << 53) as f64)
    }
}

pub fn int_to_rgb(color: i32) -> [f32; 3] {
    let r = ((color >> 16) & 0xFF) as f32 / 255.0;
    let g = ((color >> 8) & 0xFF) as f32 / 255.0;
    let b = (color & 0xFF) as f32 / 255.0;
    [r, g, b]
}

/// Pre-allocation hints sized to a typical section so a fresh buffer fills
/// without reallocating (indices run ~1.5x vertices: 6 per quad vs 4).
const SECTION_VERTEX_HINT: usize = 2048;
const SECTION_INDEX_HINT: usize = 3072;

/// Recycles each worker's section scratch (float vertices and solid indices)
/// so meshing doesn't allocate per section (vanilla reuses its
/// `ByteBufferBuilder`s the same way). Holds one set per worker; a `Vec`
/// grown far past its hint is shrunk on return so one dense section doesn't
/// keep it large. Finished meshes are sized exactly and not pooled.
struct BufferPool {
    scratch_tx: crossbeam_channel::Sender<Vec<TerrainVertex>>,
    scratch_rx: crossbeam_channel::Receiver<Vec<TerrainVertex>>,
    idx_tx: crossbeam_channel::Sender<Vec<u32>>,
    idx_rx: crossbeam_channel::Receiver<Vec<u32>>,
}

impl BufferPool {
    fn new(workers: usize) -> Self {
        let (scratch_tx, scratch_rx) = crossbeam_channel::bounded(workers);
        let (idx_tx, idx_rx) = crossbeam_channel::bounded(workers);
        Self {
            scratch_tx,
            scratch_rx,
            idx_tx,
            idx_rx,
        }
    }

    // A fresh buffer is pre-sized so filling it doesn't realloc-grow; recycled
    // buffers keep their capacity, so the pool self-tunes to real section
    // sizes.
    fn take<T>(rx: &crossbeam_channel::Receiver<Vec<T>>, hint: usize) -> Vec<T> {
        rx.try_recv().unwrap_or_else(|_| Vec::with_capacity(hint))
    }

    fn give<T>(tx: &crossbeam_channel::Sender<Vec<T>>, mut buf: Vec<T>, hint: usize) {
        if buf.capacity() > 0 {
            buf.clear();
            if buf.capacity() > 4 * hint {
                buf.shrink_to(hint);
            }
            let _ = tx.try_send(buf);
        }
    }

    fn take_scratch(&self) -> Vec<TerrainVertex> {
        Self::take(&self.scratch_rx, SECTION_VERTEX_HINT)
    }

    fn take_indices(&self) -> Vec<u32> {
        Self::take(&self.idx_rx, SECTION_INDEX_HINT)
    }

    fn recycle_scratch(&self, vertices: Vec<TerrainVertex>) {
        Self::give(&self.scratch_tx, vertices, SECTION_VERTEX_HINT);
    }

    fn recycle_indices(&self, indices: Vec<u32>) {
        Self::give(&self.idx_tx, indices, SECTION_INDEX_HINT);
    }
}

pub struct MeshDispatcher {
    /// Eternal: the camera new jobs sort their translucent quads from.
    camera: glam::DVec3,
    /// Eternal: new jobs cull buried leaf faces ([`LEAF_CULL_DEPTH`]).
    leaf_culling: super::leaf_culling::LeafCulling,
    result_rx: crossbeam_channel::Receiver<ChunkMeshData>,
    result_tx: crossbeam_channel::Sender<ChunkMeshData>,
    // Edits drain ahead of and uncapped by the bulk load lane (see
    // drain_results).
    priority_rx: crossbeam_channel::Receiver<ChunkMeshData>,
    priority_tx: crossbeam_channel::Sender<ChunkMeshData>,
    queue: Arc<MeshQueue>,
    /// The newest generation a worker has taken per column, so a generation
    /// meshes once even while it sits in successive published batches.
    /// Locked only to swap in a ring of another side ([`Self::resize_claims`]).
    claimed: Arc<parking_lot::RwLock<ChunkRing<AtomicU64>>>,
    /// The last published batch's jobs by column, reused by the next publish
    /// when it asks for the same work.
    published: HashMap<ChunkPos, Arc<PendingJob>>,
    workers: Vec<std::thread::JoinHandle<()>>,
    // Monotonic per-enqueue stamp; see `ChunkMeshData::upload_epoch`. Starts at
    // 1 so 0 means "never uploaded" on the buffer side.
    next_epoch: AtomicU64,
    render_view: OwnedBlockRenderView,
    uv_map: Arc<AtlasUVMap>,
    grass_colormap: Arc<Colormap>,
    foliage_colormap: Arc<Colormap>,
    dry_foliage_colormap: Arc<Colormap>,
    biome_climate: Arc<HashMap<u32, BiomeClimate>>,
    /// Eternal: `biome_climate` by id, which the mesher's snapshots read.
    climate_table: Arc<[BiomeClimate]>,
    /// The dimension's face-shade table; a dimension change builds a new
    /// dispatcher.
    cardinal_lighting: CardinalLighting,
    pool: Arc<BufferPool>,
    /// Eternal: moving blocks' meshes, kept for a tick.
    moving_meshes: MovingMeshCache,
}

/// Eternal: what [`MeshDispatcher::mesh_moving_block`] builds, by block
/// state, cell and model seed, at a `base` of zero. A moving piston or a
/// falling block only changes where it's drawn from frame to frame, so it
/// meshes once a game tick (when its light or cell may have changed) and is
/// shifted into place, not rebuilt every frame.
#[derive(Default)]
struct MovingMeshCache(Mutex<HashMap<MovingKey, (Instant, Arc<MovingParts>)>>);

/// A moving block's state, cell and model seed.
type MovingKey = (pomme_block::BlockState, [i32; 3], [i32; 3]);

struct MovingParts {
    vertices: Vec<TerrainVertex>,
    solid: Vec<u32>,
    cutout: Vec<u32>,
    translucent: Vec<u32>,
}

/// How long a moving block's mesh is kept: a game tick.
const MOVING_MESH_TTL: Duration = Duration::from_millis(50);

impl MovingMeshCache {
    fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
}

impl MeshDispatcher {
    /// [`Self::new`] with the grass, foliage and dry-foliage colormaps loaded
    /// from the assets (and resource packs).
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        render_view: OwnedBlockRenderView,
        uv_map: AtlasUVMap,
        resources: &dyn eternal_resources::managers::ResourceManager,
        biome_climate: Arc<HashMap<u32, BiomeClimate>>,
        cardinal_lighting: CardinalLighting,
    ) -> Self {
        Self::new(
            render_view,
            uv_map,
            Colormap::load(
                resources,
                &resource_id!("minecraft:textures/colormap/grass.png"),
            ),
            Colormap::load(
                resources,
                &resource_id!("minecraft:textures/colormap/foliage.png"),
            ),
            Colormap::load(
                resources,
                &resource_id!("minecraft:textures/colormap/dry_foliage.png"),
            ),
            biome_climate,
            cardinal_lighting,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        render_view: OwnedBlockRenderView,
        uv_map: AtlasUVMap,
        grass_colormap: Colormap,
        foliage_colormap: Colormap,
        dry_foliage_colormap: Colormap,
        biome_climate: Arc<HashMap<u32, BiomeClimate>>,
        cardinal_lighting: CardinalLighting,
    ) -> Self {
        Self::with_colormaps(
            render_view,
            Arc::new(uv_map),
            Arc::new(grass_colormap),
            Arc::new(foliage_colormap),
            Arc::new(dry_foliage_colormap),
            biome_climate,
            cardinal_lighting,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn with_colormaps(
        render_view: OwnedBlockRenderView,
        uv_map: Arc<AtlasUVMap>,
        grass_colormap: Arc<Colormap>,
        foliage_colormap: Arc<Colormap>,
        dry_foliage_colormap: Arc<Colormap>,
        biome_climate: Arc<HashMap<u32, BiomeClimate>>,
        cardinal_lighting: CardinalLighting,
    ) -> Self {
        // Bulk results are bounded for back-pressure; edit results use the
        // unbounded priority channel so they never queue behind the load
        // backlog.
        let (result_tx, result_rx) = crossbeam_channel::bounded(MAX_PENDING_RESULTS);
        let (priority_tx, priority_rx) = crossbeam_channel::unbounded();

        let queue = Arc::new(MeshQueue::new());
        let claimed = Arc::new(parking_lot::RwLock::new(ChunkRing::new(
            MIN_RING_SIDE,
            || AtomicU64::new(0),
        )));
        // Half the cores, capped. Too many saturated workers starve the
        // main/render thread during a load burst (frame spikes); the cap trades
        // some load throughput for that.
        let worker_count = (eternal_core::cores::available_parallelism() / 2).clamp(2, 16);
        let mut workers = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let queue = Arc::clone(&queue);
            let claimed = Arc::clone(&claimed);
            workers.push(
                std::thread::Builder::new()
                    .name("chunk-mesher".into())
                    .spawn(move || {
                        lower_current_thread_priority();
                        queue.run_worker(&claimed)
                    })
                    .expect("spawn chunk-mesher thread"),
            );
        }

        Self {
            result_rx,
            result_tx,
            priority_rx,
            priority_tx,
            queue,
            claimed,
            published: HashMap::new(),
            camera: glam::DVec3::ZERO,
            leaf_culling: super::leaf_culling::LeafCulling::default(),
            workers,
            next_epoch: AtomicU64::new(1),
            render_view,
            uv_map,
            grass_colormap,
            foliage_colormap,
            dry_foliage_colormap,
            climate_table: climate_table(&biome_climate),
            biome_climate,
            cardinal_lighting,
            pool: Arc::new(BufferPool::new(worker_count)),
            moving_meshes: MovingMeshCache::default(),
        }
    }

    /// The dimension's up-face shade: a shader pack's flat shade for block
    /// quads with directional shading off (Iris's `CardinalLighting.byFace`).
    pub fn up_shade(&self) -> f32 {
        self.cardinal_lighting.up
    }

    /// Negotiation precedes world population. Capture the session's new view
    /// of the same CPU assets, retaining UVs, colormaps and dimension lighting.
    pub fn recreate_for_version(&self, render_view: OwnedBlockRenderView) -> Self {
        Self::with_colormaps(
            render_view,
            Arc::clone(&self.uv_map),
            Arc::clone(&self.grass_colormap),
            Arc::clone(&self.foliage_colormap),
            Arc::clone(&self.dry_foliage_colormap),
            Arc::clone(&self.biome_climate),
            self.cardinal_lighting,
        )
    }

    pub fn set_biome_climate(&mut self, climate: Arc<HashMap<u32, BiomeClimate>>) {
        self.climate_table = climate_table(&climate);
        self.biome_climate = climate;
        self.moving_meshes.clear();
    }

    pub fn set_block_tags(&mut self, tags: Arc<BlockTags>) {
        self.render_view.set_tags(tags);
        self.moving_meshes.clear();
    }

    /// How each block state looks in distant terrain, from this
    /// dispatcher's textures, colormaps and biomes.
    pub fn distant_colors(&self) -> Arc<crate::distant::colors::DistantColors> {
        Arc::new(crate::distant::colors::DistantColors::new(
            self.render_view.clone(),
            Arc::clone(&self.uv_map),
            Arc::clone(&self.biome_climate),
            self.colormaps(),
        ))
    }

    /// (grass, foliage, dry foliage) colormaps, shared with the particle
    /// store for break-particle tinting.
    pub fn colormaps(&self) -> (Arc<Colormap>, Arc<Colormap>, Arc<Colormap>) {
        (
            Arc::clone(&self.grass_colormap),
            Arc::clone(&self.foliage_colormap),
            Arc::clone(&self.dry_foliage_colormap),
        )
    }

    /// Replaces the workers' pending work with `requests`, in vanilla
    /// `SectionTaskDynamicQueue` order from `camera`. Async worker path,
    /// vanilla's default `prioritizeChunkUpdates = NONE`; player edits use
    /// [`Self::mesh_sections_now`] instead.
    pub fn publish<E: ColumnExtra>(
        &mut self,
        chunk_store: &ChunkStore<E>,
        camera: glam::DVec3,
        requests: Vec<MeshRequest>,
    ) {
        self.camera = camera;
        let mut previous = std::mem::take(&mut self.published);
        let mut recompiles = Vec::new();
        let mut initial = Vec::new();
        for request in requests {
            let job = match previous.remove(&request.pos) {
                Some(job) if job.serves(&request) => job,
                _ => Arc::new(self.pending_job(chunk_store, request)),
            };
            let entry = (column_dist_sq(job.pos, camera), job);
            if entry.1.is_recompile {
                recompiles.push(entry);
            } else {
                initial.push(entry);
            }
        }
        let jobs = poll_order(recompiles, initial);
        self.published = jobs.iter().map(|job| (job.pos, Arc::clone(job))).collect();
        let t = std::time::Instant::now();
        self.queue.publish(jobs, self.workers.len());
        eternal_core::slow_frames::add("publish/queue", t.elapsed());
    }

    fn pending_job<E: ColumnExtra>(
        &self,
        chunk_store: &ChunkStore<E>,
        request: MeshRequest,
    ) -> PendingJob {
        PendingJob {
            pos: request.pos,
            lod: request.lod,
            incarnation: request.incarnation,
            content_gen: request.content_gen,
            upload_epoch: self.next_epoch.fetch_add(1, Ordering::Relaxed),
            sections: request.sections,
            is_recompile: request.recompile,
            enqueued_at: std::time::Instant::now(),
            snapshot: Mutex::new(Some(self.build_snapshot(chunk_store, request.pos))),
            render_view: self.render_view.clone(),
            uv_map: Arc::clone(&self.uv_map),
            tx: if request.recompile {
                self.priority_tx.clone()
            } else {
                self.result_tx.clone()
            },
            pool: Arc::clone(&self.pool),
        }
    }

    /// Eternal: whether jobs made from here on cull buried leaf faces;
    /// returns whether that changed, so the caller can mesh again.
    pub fn set_leaf_culling(&mut self, mode: super::leaf_culling::LeafCulling) -> bool {
        std::mem::replace(&mut self.leaf_culling, mode) != mode
    }

    /// Eternal: where the camera is, for the jobs made from here on to sort
    /// their translucent quads from.
    pub fn set_camera(&mut self, camera: glam::DVec3) {
        self.camera = camera;
    }

    /// The newest generation a worker has taken for `pos`.
    pub fn claimed_generation(&self, pos: ChunkPos) -> u64 {
        self.claimed.read().get(pos).load(Ordering::Acquire)
    }

    /// Retires `pos`'s queued work when it unloads: `generation` is newer
    /// than anything queued for it, and older than its next load's.
    pub fn cancel(&self, pos: ChunkPos, generation: u64) {
        self.claimed
            .read()
            .get(pos)
            .fetch_max(generation, Ordering::AcqRel);
    }

    /// The side of the chunk store grid the claims are kept for.
    pub fn ring_side(&self) -> i32 {
        self.claimed.read().side()
    }

    /// Eternal: follows the chunk store's grid to `ring_side`, carrying over
    /// the claims of the columns it holds (`held`), and drops the queued
    /// work: a claim the new ring lost could let a worker mesh an unloaded
    /// column's old job. The caller asks for the work again
    /// ([`super::mesh_columns::MeshColumns::resize`]).
    pub fn resize_claims(&mut self, ring_side: i32, held: impl IntoIterator<Item = ChunkPos>) {
        let ring = ChunkRing::new(ring_side, || AtomicU64::new(0));
        {
            let mut claimed = self.claimed.write();
            for pos in held {
                ring.get(pos)
                    .fetch_max(claimed.get(pos).load(Ordering::Acquire), Ordering::AcqRel);
            }
            *claimed = ring;
        }
        self.published.clear();
        self.queue.publish(Vec::new(), 0);
    }

    /// Vanilla `compileSync` (`PrioritizeChunkUpdates.PLAYER_AFFECTED`): mesh
    /// a column's edited sections on the calling thread so a player edit is
    /// renderable the same frame, skipping the worker round-trip. One
    /// snapshot serves the whole span.
    pub fn mesh_sections_now<E: ColumnExtra>(
        &self,
        chunk_store: &ChunkStore<E>,
        pos: ChunkPos,
        sections: std::ops::Range<i32>,
        content_gen: u64,
    ) -> ChunkMeshData {
        let started_at = std::time::Instant::now();
        let mut snapshot = self.build_snapshot(chunk_store, pos);
        let mut mesh = mesh_chunk_snapshot(
            &mut snapshot,
            pos,
            self.render_view.as_view(),
            &self.uv_map,
            0,
            sections,
            &self.pool,
        );
        mesh.content_gen = content_gen;
        mesh.upload_epoch = self.next_epoch.fetch_add(1, Ordering::Relaxed);
        mesh.mesh_ms = started_at.elapsed().as_secs_f32() * 1000.0;
        mesh
    }

    /// Vanilla `MovingBlockFeatureRenderer`: one block tessellated as terrain
    /// against a world that is air apart from it, so every face draws and only
    /// the light and biome come from the level. `cell` is the block's
    /// `MovingBlockRenderState.blockPos` (light, biome and model offset);
    /// vertices sit at `base` plus the model, in the coordinates of whatever
    /// origin the caller draws them at.
    pub fn mesh_moving_block<E: ColumnExtra>(
        &self,
        chunk_store: &ChunkStore<E>,
        state: pomme_block::BlockState,
        cell: [i32; 3],
        seed_pos: [i32; 3],
        base: [f32; 3],
    ) -> MovingBlockMesh {
        // Eternal: meshed once a tick at the origin, then moved to `base`.
        let key = (state, cell, seed_pos);
        let now = Instant::now();
        let lock = || {
            self.moving_meshes
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        let cached = lock()
            .get(&key)
            .filter(|(at, _)| now.duration_since(*at) < MOVING_MESH_TTL)
            .map(|(_, parts)| Arc::clone(parts));
        let parts = cached.unwrap_or_else(|| {
            let parts = Arc::new(self.mesh_moving_parts(chunk_store, state, cell, seed_pos));
            let mut entries = lock();
            if entries.len() >= 256 {
                entries.retain(|_, (at, _)| now.duration_since(*at) < MOVING_MESH_TTL);
            }
            entries.insert(key, (now, Arc::clone(&parts)));
            parts
        });
        let base = glam::Vec3::from(base);
        let moved: Vec<TerrainVertex> = parts
            .vertices
            .iter()
            .map(|v| TerrainVertex {
                position: (glam::Vec3::from(v.position) + base).to_array(),
                ..*v
            })
            .collect();
        MovingBlockMesh {
            vertices: TerrainVertices::pack(&moved),
            solid: parts.solid.clone(),
            cutout: parts.cutout.clone(),
            translucent: parts.translucent.clone(),
        }
    }

    /// The moving block's mesh with its model at the origin.
    fn mesh_moving_parts<E: ColumnExtra>(
        &self,
        chunk_store: &ChunkStore<E>,
        state: pomme_block::BlockState,
        cell: [i32; 3],
        seed_pos: [i32; 3],
    ) -> MovingParts {
        let [x, y, z] = cell;
        let mut snapshot = self.build_snapshot(
            chunk_store,
            ChunkPos::new(x.div_euclid(16), z.div_euclid(16)),
        );
        let blocks = GridBox::spanning([x - 1, y - 1, z - 1], [x + 1, y + 1, z + 1]);
        let mut states = vec![pomme_block::BlockState::AIR; blocks.len()];
        states[blocks.index(cell).expect("the cell is the box's centre")] = state;
        snapshot.blocks = Some(BlockSlice { blocks, states });
        snapshot.tint_biome = Some(snapshot.get_biome(x, y, z));

        let mut sink = MeshSink::default();
        let model_offset = snapshot
            .block_state_table
            .block_state_data(state)
            .block_position_offset(x, z);
        let model_pos = model_offset.as_vec3().to_array();
        emit_block_model(
            &mut sink,
            model_pos,
            state,
            ModelSeed::At(seed_pos),
            &snapshot,
            self.render_view.as_view(),
            &self.uv_map,
            x,
            y,
            z,
        );
        // Eternal: the block state a shader pack's `mc_Entity` comes from.
        for vertex in &mut sink.vertices {
            vertex.block = state.id();
        }
        MovingParts {
            vertices: sink.vertices,
            solid: sink.solid,
            cutout: sink.cutout,
            translucent: sink.translucent,
        }
    }

    /// Point-in-time snapshot of `pos`'s mesh neighbourhood: chunk arcs plus
    /// shared handles to their light data.
    fn build_snapshot<E: ColumnExtra>(
        &self,
        chunk_store: &ChunkStore<E>,
        pos: ChunkPos,
    ) -> ChunkStoreSnapshot {
        ChunkStoreSnapshot {
            block_state_table: self.render_view.block_state_table(),
            block_tags: Arc::clone(self.render_view.tags()),
            // Eternal: indexed `(dx + 1) * 3 + (dz + 1)`, which is the order
            // `column_neighborhood` walks.
            center: pos,
            chunks: neighbourhood_array(pos, |p| chunk_store.get_chunk(&p)),
            light: neighbourhood_array(pos, |p| {
                chunk_store.light_data.get(&(p.x, p.z)).map(Arc::clone)
            }),
            grass_colormap: Arc::clone(&self.grass_colormap),
            foliage_colormap: Arc::clone(&self.foliage_colormap),
            dry_foliage_colormap: Arc::clone(&self.dry_foliage_colormap),
            biome_climate: Arc::clone(&self.climate_table),
            cardinal_lighting: self.cardinal_lighting,
            min_y: chunk_store.min_y(),
            height: chunk_store.height(),
            blocks: None,
            climates: None,
            light_levels: None,
            tint_biome: None,
            uniform_tints: None,
            camera: self.camera,
            leaf_culling: self.leaf_culling,
        }
    }

    /// Every finished edit, then the finished bulk loads, less the `held`
    /// earlier ones the caller still has waiting to upload
    /// ([`MAX_PENDING_RESULTS`]).
    pub fn drain_results(&self, held: usize) -> impl Iterator<Item = ChunkMeshData> + '_ {
        self.priority_rx.try_iter().chain(
            self.result_rx
                .try_iter()
                .take(MAX_PENDING_RESULTS.saturating_sub(held)),
        )
    }
}

impl Drop for MeshDispatcher {
    fn drop(&mut self) {
        self.queue.close();
        // Drop the result receiver so a worker blocked in a full bounded send
        // unblocks with a disconnect error instead of deadlocking the joins.
        let (_tx, rx) = crossbeam_channel::bounded(0);
        drop(std::mem::replace(&mut self.result_rx, rx));
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

const MAX_RECOMPILE_QUOTA: i32 = 2;

/// One column's dirty span, as `MeshColumns::requests` asks for it.
pub struct MeshRequest {
    pub pos: ChunkPos,
    pub lod: u32,
    pub incarnation: u64,
    pub content_gen: u64,
    pub sections: std::ops::Range<i32>,
    /// Re-meshes sections an edit changed (vanilla's "recompile").
    pub recompile: bool,
}

/// A pending chunk-mesh job: a point-in-time snapshot of the neighbourhood plus
/// everything `mesh_chunk_snapshot` needs. Gathered on the calling thread
/// (chunk data isn't shareable across threads), then meshed by the worker
/// that claims its generation, which takes the snapshot.
struct PendingJob {
    pos: ChunkPos,
    lod: u32,
    incarnation: u64,
    content_gen: u64,
    upload_epoch: u64,
    sections: std::ops::Range<i32>,
    is_recompile: bool,
    enqueued_at: std::time::Instant,
    snapshot: Mutex<Option<ChunkStoreSnapshot>>,
    render_view: OwnedBlockRenderView,
    uv_map: Arc<AtlasUVMap>,
    tx: crossbeam_channel::Sender<ChunkMeshData>,
    pool: Arc<BufferPool>,
}

impl PendingJob {
    fn serves(&self, request: &MeshRequest) -> bool {
        self.incarnation == request.incarnation
            && self.content_gen == request.content_gen
            && self.lod == request.lod
            && self.sections == request.sections
            && self.is_recompile == request.recompile
    }

    fn run(&self, mut snapshot: ChunkStoreSnapshot) {
        let started_at = std::time::Instant::now();
        let mut mesh = mesh_chunk_snapshot(
            &mut snapshot,
            self.pos,
            self.render_view.as_view(),
            &self.uv_map,
            self.lod,
            self.sections.clone(),
            &self.pool,
        );
        let meshed_at = std::time::Instant::now();
        mesh.incarnation = self.incarnation;
        mesh.content_gen = self.content_gen;
        mesh.upload_epoch = self.upload_epoch;
        mesh.queue_ms = (started_at - self.enqueued_at).as_secs_f32() * 1000.0;
        mesh.mesh_ms = (meshed_at - started_at).as_secs_f32() * 1000.0;
        if self.is_recompile {
            mesh.timing = Some(RemeshTiming {
                enqueued_at: self.enqueued_at,
                started_at,
                meshed_at,
            });
        }
        let _ = self.tx.send(mesh);
    }
}

/// X/Z (column) distance from `cam` to a chunk's centre. Meshing order is
/// purely horizontal distance; occlusion gates drawing, not meshing.
fn column_dist_sq(pos: ChunkPos, cam: glam::DVec3) -> f64 {
    let dx = (pos.x as f64 * 16.0 + 8.0) - cam.x;
    let dz = (pos.z as f64 * 16.0 + 8.0) - cam.z;
    dx * dx + dz * dz
}

/// Vanilla `SectionTaskDynamicQueue.poll` run over a whole batch: the nearest
/// task first, with a recompile closer than the nearest initial compile taken
/// ahead of it at most `MAX_RECOMPILE_QUOTA` times in a row.
fn poll_order<T>(mut recompiles: Vec<(f64, T)>, mut initial: Vec<(f64, T)>) -> Vec<T> {
    recompiles.sort_by(|a, b| a.0.total_cmp(&b.0));
    initial.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut order = Vec::with_capacity(recompiles.len() + initial.len());
    let mut recompiles = recompiles.into_iter().peekable();
    let mut initial = initial.into_iter().peekable();
    let mut quota = MAX_RECOMPILE_QUOTA;
    loop {
        let take_recompile = match (recompiles.peek(), initial.peek()) {
            (None, None) => break,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some((rd, _)), Some((id, _))) => quota > 0 && rd < id,
        };
        let next = if take_recompile {
            quota -= 1;
            recompiles.next()
        } else {
            quota = MAX_RECOMPILE_QUOTA;
            initial.next()
        };
        order.extend(next.map(|(_, job)| job));
    }
    order
}

/// One published batch, taken front to back by the workers.
struct Batch {
    jobs: Box<[Arc<PendingJob>]>,
    next: AtomicUsize,
}

impl Batch {
    fn take(&self) -> Option<&Arc<PendingJob>> {
        self.jobs.get(self.next.fetch_add(1, Ordering::Relaxed))
    }

    fn exhausted(&self) -> bool {
        self.next.load(Ordering::Relaxed) >= self.jobs.len()
    }
}

/// The workers' pending work: the latest published batch, which each publish
/// replaces wholesale. A worker leaves a superseded batch at its next job.
struct MeshQueue {
    batch: Mutex<Arc<Batch>>,
    /// Bumped by every publish.
    published: AtomicU64,
    available: Condvar,
    closed: AtomicBool,
}

impl MeshQueue {
    fn new() -> Self {
        Self {
            batch: Mutex::new(Arc::new(Batch {
                jobs: Box::new([]),
                next: AtomicUsize::new(0),
            })),
            published: AtomicU64::new(0),
            available: Condvar::new(),
            closed: AtomicBool::new(false),
        }
    }

    fn publish(&self, jobs: Vec<Arc<PendingJob>>, workers: usize) {
        let woken = jobs.len().min(workers);
        let batch = Arc::new(Batch {
            jobs: jobs.into_boxed_slice(),
            next: AtomicUsize::new(0),
        });
        // Bound so the replaced batch drops after the lock is released.
        let replaced = {
            let mut current = self.batch.lock().unwrap();
            self.published.fetch_add(1, Ordering::Release);
            std::mem::replace(&mut *current, batch)
        };
        // Eternal: as many workers woken as there are jobs: waking all of
        // them for a few jobs cost the main thread the wake-ups.
        let t = std::time::Instant::now();
        for _ in 0..woken {
            self.available.notify_one();
        }
        eternal_core::slow_frames::add("publish/notify", t.elapsed());
        drop(replaced);
    }

    fn close(&self) {
        // Under the lock, so a worker between its check and its wait sees it.
        let guard = self.batch.lock().unwrap();
        self.closed.store(true, Ordering::Release);
        drop(guard);
        self.available.notify_all();
    }

    fn run_worker(&self, claimed: &parking_lot::RwLock<ChunkRing<AtomicU64>>) {
        let mut seen = u64::MAX;
        loop {
            let batch = {
                let mut current = self.batch.lock().unwrap();
                loop {
                    if self.closed.load(Ordering::Acquire) {
                        return;
                    }
                    let published = self.published.load(Ordering::Acquire);
                    if published != seen || !current.exhausted() {
                        seen = published;
                        break Arc::clone(&current);
                    }
                    current = self.available.wait(current).unwrap();
                }
            };
            while self.published.load(Ordering::Acquire) == seen
                && let Some(job) = batch.take()
            {
                // Each generation meshes once: the first worker to raise the
                // column's claim takes the job's snapshot.
                let generation = job.content_gen;
                let won = claimed
                    .read()
                    .get(job.pos)
                    .try_update(Ordering::AcqRel, Ordering::Acquire, |taken| {
                        (taken < generation).then_some(generation)
                    })
                    .is_ok();
                let Some(snapshot) = won.then(|| job.snapshot.lock().unwrap().take()).flatten()
                else {
                    continue;
                };
                // A panicking job must not kill the worker thread; its column
                // stays unmeshed until it is next marked dirty.
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run(snapshot)))
                    .is_err()
                {
                    tracing::error!("chunk mesh job panicked; worker continuing");
                }
            }
        }
    }
}

/// Run mesh workers below normal priority so the OS preempts them for the
/// main/render thread during a load burst, while they still use idle cores.
#[cfg(windows)]
pub fn lower_current_thread_priority() {
    const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadPriority(thread: isize, priority: i32) -> i32;
    }
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

// Eternal: Linux nice values belong to the thread, so `setpriority` with
// `who` 0 lowers only the calling worker, the way BELOW_NORMAL does above.
#[cfg(target_os = "linux")]
pub fn lower_current_thread_priority() {
    const PRIO_PROCESS: i32 = 0;
    const NICE: i32 = 5;
    const SCHED_BATCH: i32 = 3;
    #[repr(C)]
    struct SchedParam {
        priority: i32,
    }
    unsafe extern "C" {
        fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        fn sched_setscheduler(pid: i32, policy: i32, param: *const SchedParam) -> i32;
    }
    // Eternal: and as a batch thread, which the kernel never lets preempt a
    // normal one when it wakes (a waking worker had held the main thread up
    // to 4.8 ms while flying, 2026-12-18); it still gets its share at the
    // next tick or an idle core. Set first: changing the policy keeps the
    // nice value only on newer kernels.
    unsafe {
        sched_setscheduler(0, SCHED_BATCH, &SchedParam { priority: 0 });
        setpriority(PRIO_PROCESS, 0, NICE);
    }
    // Eternal: a background worker may use every core, not only the
    // performance cores the game keeps to (`eternal_core::cores`).
    eternal_core::cores::release_to_all_cores();
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn lower_current_thread_priority() {
    // TODO: lower priority on non-Windows (libc::nice / pthread_setschedparam).
}

/// Eternal: `f` of each column of `pos`'s 3x3, indexed
/// `(dx + 1) * 3 + (dz + 1)`.
fn neighbourhood_array<T>(
    pos: ChunkPos,
    mut f: impl FnMut(ChunkPos) -> Option<T>,
) -> [Option<T>; 9] {
    std::array::from_fn(|i| {
        f(ChunkPos::new(
            pos.x + i as i32 / 3 - 1,
            pos.z + i as i32 % 3 - 1,
        ))
    })
}

/// Eternal: the climates by biome id, in a flat table the mesher reads
/// instead of hashing every lookup.
fn climate_table(map: &HashMap<u32, BiomeClimate>) -> Arc<[BiomeClimate]> {
    let len = map.keys().max().map_or(0, |max| *max as usize + 1);
    (0..len as u32)
        .map(|id| map.get(&id).copied().unwrap_or_default())
        .collect()
}

struct ChunkStoreSnapshot {
    block_state_table: BlockStateTable,
    block_tags: Arc<BlockTags>,
    /// Eternal: the column the 3x3 below is centred on.
    center: ChunkPos,
    chunks: [Option<Arc<parking_lot::RwLock<chunk::Chunk>>>; 9],
    light: [Option<Arc<eternal_world::chunk::ChunkLightData>>; 9],
    grass_colormap: Arc<Colormap>,
    foliage_colormap: Arc<Colormap>,
    dry_foliage_colormap: Arc<Colormap>,
    /// Eternal: by biome id; an id past the end reads as the default.
    biome_climate: Arc<[BiomeClimate]>,
    cardinal_lighting: CardinalLighting,
    min_y: i32,
    height: u32,
    /// The meshed span's blocks, copied in by `mesh_chunk_snapshot`.
    blocks: Option<BlockSlice>,
    /// The meshed span's biome climates, filled as tints sample them.
    climates: Option<ClimateCache>,
    /// The meshed span's light levels, filled as faces sample them.
    light_levels: Option<LazyGrid<u8>>,
    /// One biome every tint reads, unblended: vanilla `MovingBlockRenderState`
    /// tints a moving block from the biome of the cell it left. `None` for
    /// terrain, which blends the biomes around each block.
    tint_biome: Option<u32>,
    /// Eternal: the column's tints when one biome covers everything they
    /// read ([`uniform_tints::UniformTints`]).
    uniform_tints: Option<uniform_tints::UniformTints>,
    /// Eternal: where the camera was as the job was made, which the
    /// translucent quads sort from.
    camera: glam::DVec3,
    /// Eternal: leaf faces buried in a canopy go ([`LEAF_CULL_DEPTH`]).
    leaf_culling: super::leaf_culling::LeafCulling,
}

/// An axis-aligned box of grid cells, laid out X-major then Z, Y innermost
/// (the mesher walks columns bottom to top).
struct GridBox {
    min: [i32; 3],
    size: [i32; 3],
}

impl GridBox {
    /// The meshed span `ys` of column `pos`, plus a one-block border.
    fn bordered_column(pos: ChunkPos, ys: std::ops::Range<i32>) -> Self {
        Self::spanning(
            [pos.x * 16 - 1, ys.start - 1, pos.z * 16 - 1],
            [pos.x * 16 + 16, ys.end, pos.z * 16 + 16],
        )
    }

    fn spanning(min: [i32; 3], max_inclusive: [i32; 3]) -> Self {
        let size = std::array::from_fn(|i| max_inclusive[i] - min[i] + 1);
        Self { min, size }
    }

    fn len(&self) -> usize {
        (self.size[0] * self.size[1] * self.size[2]) as usize
    }

    fn index(&self, cell: [i32; 3]) -> Option<usize> {
        // Unsigned, so one compare per axis also rejects cells below `min`.
        let [x, y, z]: [u32; 3] = std::array::from_fn(|i| cell[i].wrapping_sub(self.min[i]) as u32);
        let [size_x, size_y, size_z] = self.size.map(|size| size as u32);
        let inside = (x < size_x) & (y < size_y) & (z < size_z);
        inside.then(|| ((x * size_z + z) * size_y + y) as usize)
    }
}

/// A [`GridBox`] of values computed on first read.
struct LazyGrid<T: Copy> {
    cells: GridBox,
    slots: Vec<std::cell::Cell<Option<T>>>,
}

impl<T: Copy> LazyGrid<T> {
    fn new(cells: GridBox) -> Self {
        Self {
            slots: vec![std::cell::Cell::new(None); cells.len()],
            cells,
        }
    }

    /// The cached value at `cell`, computing it with `f` on first read, or
    /// `None` outside the grid.
    fn get_or_insert_with(&self, cell: [i32; 3], f: impl FnOnce() -> T) -> Option<T> {
        let slot = &self.slots[self.cells.index(cell)?];
        Some(slot.get().unwrap_or_else(|| {
            let value = f();
            slot.set(Some(value));
            value
        }))
    }
}

/// Biome climate per biome cell (4 blocks in X/Z, exact Y) over the meshed
/// span plus the tint blend radius: each tinted face blends 25 samples, and
/// neighbouring faces share nearly all of them.
struct ClimateCache {
    /// Per cell, its index into `climates`.
    indices: LazyGrid<u16>,
    /// Distinct `(biome id, climate)` pairs seen so far.
    climates: std::cell::RefCell<Vec<(u32, BiomeClimate)>>,
}

impl ClimateCache {
    fn new(pos: ChunkPos, ys: std::ops::Range<i32>) -> Self {
        // A tint samples its block's Y or one off it (`tint_sample_y`), blended
        // over the X/Z radius around blocks up to one outside the column.
        // Eternal: as far as the widest Biome Blend reaches.
        let reach = 1 + super::mesh_options::MAX_BIOME_BLEND;
        Self {
            indices: LazyGrid::new(GridBox::spanning(
                Self::cell([pos.x * 16 - reach, ys.start - 2, pos.z * 16 - reach]),
                Self::cell([pos.x * 16 + 15 + reach, ys.end + 1, pos.z * 16 + 15 + reach]),
            )),
            climates: Default::default(),
        }
    }

    fn cell([x, y, z]: [i32; 3]) -> [i32; 3] {
        [x.div_euclid(4), y, z.div_euclid(4)]
    }
}

/// The meshed span's block states plus a one-block border, copied once per
/// job so the mesher's per-block and neighbour reads are array loads
/// (Sodium's `WorldSlice`). Cells in chunks outside the snapshot hold air,
/// as [`ChunkStoreSnapshot::get_block_state`] reads them.
struct BlockSlice {
    blocks: GridBox,
    states: Vec<pomme_block::BlockState>,
}

impl BlockSlice {
    fn build<'a>(
        chunks: impl Iterator<Item = (ChunkPos, &'a Arc<parking_lot::RwLock<chunk::Chunk>>)>,
        pos: ChunkPos,
        min_y: i32,
        ys: std::ops::Range<i32>,
    ) -> Self {
        let blocks = GridBox::bordered_column(pos, ys);
        let mut states = vec![pomme_block::BlockState::AIR; blocks.len()];
        let [min_x, min_y_box, min_z] = blocks.min;
        let [size_x, size_y, size_z] = blocks.size;
        let y_end = min_y_box + size_y;
        for (chunk_pos, chunk) in chunks {
            let chunk = chunk.read();
            let span = |chunk_min: i32, box_min: i32, box_size: i32| {
                chunk_min.max(box_min)..(chunk_min + 16).min(box_min + box_size)
            };
            // One section's rows at a time, each a run of the box's Y-innermost
            // layout.
            let mut y = min_y_box;
            while y < y_end {
                let run_end = (min_y + ((y - min_y).div_euclid(16) + 1) * 16).min(y_end);
                let rows = y..run_end;
                y = run_end;
                // Out-of-range Y stays air, as does an all-air section.
                let Some(section) = chunk.section(rows.start, min_y) else {
                    continue;
                };
                let single = section.single_block_state();
                if single == Some(pomme_block::BlockState::AIR) {
                    continue;
                }
                for x in span(chunk_pos.x * 16, min_x, size_x) {
                    for z in span(chunk_pos.z * 16, min_z, size_z) {
                        let base = blocks
                            .index([x, rows.start, z])
                            .expect("span lies inside the box");
                        let run = &mut states[base..base + rows.len()];
                        let Some(state) = single else {
                            let (lx, lz) = ((x & 15) as u32, (z & 15) as u32);
                            for (cell, y) in run.iter_mut().zip(rows.clone()) {
                                *cell = section.get_block_state(
                                    lx,
                                    (y - min_y).rem_euclid(16) as u32,
                                    lz,
                                );
                            }
                            continue;
                        };
                        run.fill(state);
                    }
                }
            }
        }
        Self { blocks, states }
    }

    /// Reads around the section whose minimum corner is `origin`, in
    /// section-relative coordinates from -1 to 16 on each axis: the section
    /// and its one-block border, all inside the box.
    fn section_reader(&self, origin: [i32; 3]) -> impl Fn(i32, i32, i32) -> BlockState + '_ {
        let [_, size_y, size_z] = self.blocks.size;
        let base = self
            .blocks
            .index(origin)
            .expect("the section lies inside the box") as i32;
        move |x, y, z| {
            debug_assert!([x, y, z].iter().all(|c| (-1..=16).contains(c)));
            self.states[(base + (x * size_z + z) * size_y + y) as usize]
        }
    }

    fn get(&self, x: i32, y: i32, z: i32) -> Option<pomme_block::BlockState> {
        Some(self.states[self.blocks.index([x, y, z])?])
    }
}

impl ChunkStoreSnapshot {
    /// Eternal: where column `(cx, cz)` sits in the 3x3 arrays, `None` past
    /// it.
    #[inline]
    fn neighbour_slot(&self, cx: i32, cz: i32) -> Option<usize> {
        let dx = cx.wrapping_sub(self.center.x).wrapping_add(1);
        let dz = cz.wrapping_sub(self.center.z).wrapping_add(1);
        ((0..3).contains(&dx) && (0..3).contains(&dz)).then(|| (dx * 3 + dz) as usize)
    }

    /// Eternal: the loaded columns of the 3x3 with their positions.
    fn columns(&self) -> impl Iterator<Item = (ChunkPos, &Arc<parking_lot::RwLock<chunk::Chunk>>)> {
        let center = self.center;
        self.chunks.iter().enumerate().filter_map(move |(i, c)| {
            let (dx, dz) = (i as i32 / 3 - 1, i as i32 % 3 - 1);
            Some((ChunkPos::new(center.x + dx, center.z + dz), c.as_ref()?))
        })
    }

    /// Whether the block at `pos` draws its face toward `direction`
    /// ([`should_render_face`] against the neighbour there).
    fn face_shown(&self, pos: [i32; 3], direction: Direction) -> bool {
        self.face_shown_of(self.state_data(pos), pos, direction)
    }

    /// [`Self::face_shown`] for a caller that already holds the block's data.
    fn face_shown_of(&self, data: &BlockStateData, pos: [i32; 3], direction: Direction) -> bool {
        let offset = direction.offset();
        let neighbour = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
        let neighbour_data = self.state_data(neighbour);
        // Eternal: Fast leaves hide every face between two leaves.
        let fast_leaves =
            super::mesh_options::fast_leaves() && data.is_leaves() && neighbour_data.is_leaves();
        should_render_face(data, neighbour_data, direction)
            && !fast_leaves
            && !(data.is_leaves()
                && neighbour_data.is_leaves()
                && self.leaf_hidden(pos, neighbour, offset))
    }

    /// Eternal: whether Leaf Culling's mode hides a leaf face that looks at
    /// a leaf across `offset`.
    fn leaf_hidden(&self, pos: [i32; 3], neighbour: [i32; 3], offset: [i32; 3]) -> bool {
        use super::leaf_culling::LeafCulling;
        match self.leaf_culling {
            LeafCulling::Off => false,
            LeafCulling::Depth => self.leaves_beyond(neighbour, offset),
            LeafCulling::Fast => true,
            LeafCulling::Check => {
                let behind = [pos[0] - offset[0], pos[1] - offset[1], pos[2] - offset[2]];
                self.state_data(behind).is_leaves()
            }
        }
    }

    /// Eternal: whether the [`LEAF_CULL_DEPTH`] - 1 blocks past `from` along
    /// `offset` are leaves too, so a leaf face looking that way is buried
    /// that deep in the canopy. Past the meshed span's border it says no,
    /// keeping the face.
    fn leaves_beyond(&self, from: [i32; 3], offset: [i32; 3]) -> bool {
        let Some(blocks) = &self.blocks else {
            return false;
        };
        (1..LEAF_CULL_DEPTH).all(|i| {
            let [x, y, z] = std::array::from_fn(|axis| from[axis] + offset[axis] * i);
            blocks
                .get(x, y, z)
                .is_some_and(|state| self.block_state_table.block_state_data(state).is_leaves())
        })
    }
}

impl LightSource for ChunkStoreSnapshot {
    fn state_data(&self, [x, y, z]: [i32; 3]) -> &BlockStateData {
        self.block_state_table
            .block_state_data(self.get_block_state(x, y, z))
    }

    fn levels(&self, [x, y, z]: [i32; 3]) -> LightLevels {
        self.get_light(x, y, z)
    }
}

impl ChunkStoreSnapshot {
    /// Vanilla `BlockModelLighter`: an unshaded face takes the table's up
    /// value, which is the brightest in both tables.
    fn shade(&self, face: Option<Direction>) -> f32 {
        face.map_or(self.cardinal_lighting.up, |dir| {
            self.cardinal_lighting.by_face(dir)
        })
    }

    fn get_block_state(&self, x: i32, y: i32, z: i32) -> pomme_block::BlockState {
        if let Some(state) = self.blocks.as_ref().and_then(|b| b.get(x, y, z)) {
            return state;
        }
        let Some(chunk_lock) = self
            .neighbour_slot(x.div_euclid(16), z.div_euclid(16))
            .and_then(|slot| self.chunks[slot].as_ref())
        else {
            return pomme_block::BlockState::AIR;
        };

        let c = chunk_lock.read();
        c.block_state(x, y, z, self.min_y)
    }

    fn min_y(&self) -> i32 {
        self.min_y
    }

    fn height(&self) -> u32 {
        self.height
    }

    fn get_biome(&self, x: i32, y: i32, z: i32) -> u32 {
        let Some(chunk_lock) = self
            .neighbour_slot(x.div_euclid(16), z.div_euclid(16))
            .and_then(|slot| self.chunks[slot].as_ref())
        else {
            return 0;
        };
        chunk_lock
            .read()
            .biome(x, y, z, self.min_y)
            .unwrap_or_default()
    }

    fn climate_at(&self, x: i32, y: i32, z: i32) -> BiomeClimate {
        if let Some(biome) = self.tint_biome {
            return self.biome_climate_of(biome);
        }
        let biome = || self.get_biome(x, y, z);
        let Some(cache) = &self.climates else {
            return self.biome_climate_of(biome());
        };
        let index = cache
            .indices
            .get_or_insert_with(ClimateCache::cell([x, y, z]), || {
                let biome = biome();
                let mut climates = cache.climates.borrow_mut();
                let i = climates
                    .iter()
                    .position(|&(b, _)| b == biome)
                    .unwrap_or_else(|| {
                        climates.push((biome, self.biome_climate_of(biome)));
                        climates.len() - 1
                    });
                i as u16
            });
        match index {
            Some(i) => cache.climates.borrow()[i as usize].1,
            None => self.biome_climate_of(biome()),
        }
    }

    fn biome_climate_of(&self, biome: u32) -> BiomeClimate {
        self.biome_climate
            .get(biome as usize)
            .copied()
            .unwrap_or_default()
    }

    fn grass_color_at(&self, x: i32, y: i32, z: i32) -> [f32; 3] {
        grass_color(&self.climate_at(x, y, z), &self.grass_colormap, x, z)
    }

    fn foliage_color_at(&self, x: i32, y: i32, z: i32) -> [f32; 3] {
        foliage_color(&self.climate_at(x, y, z), &self.foliage_colormap)
    }

    fn dry_foliage_color_at(&self, x: i32, y: i32, z: i32) -> [f32; 3] {
        dry_foliage_color(&self.climate_at(x, y, z), &self.dry_foliage_colormap)
    }

    fn water_color_at(&self, x: i32, y: i32, z: i32) -> [f32; 3] {
        self.climate_at(x, y, z).water_color
    }

    fn grass_tint(&self, x: i32, y: i32, z: i32) -> [f32; 3] {
        if let Some(color) = self.uniform_tints.as_ref().and_then(|u| u.grass) {
            return color;
        }
        if self.tint_biome.is_some() {
            return self.grass_color_at(x, y, z);
        }
        blend_color(x, z, |bx, bz| self.grass_color_at(bx, y, bz))
    }

    fn foliage_tint(&self, x: i32, y: i32, z: i32) -> [f32; 3] {
        if let Some(color) = self.uniform_tints.as_ref().map(|u| u.foliage) {
            return color;
        }
        if self.tint_biome.is_some() {
            return self.foliage_color_at(x, y, z);
        }
        blend_color(x, z, |bx, bz| self.foliage_color_at(bx, y, bz))
    }

    fn dry_foliage_tint(&self, x: i32, y: i32, z: i32) -> [f32; 3] {
        if let Some(color) = self.uniform_tints.as_ref().map(|u| u.dry_foliage) {
            return color;
        }
        if self.tint_biome.is_some() {
            return self.dry_foliage_color_at(x, y, z);
        }
        blend_color(x, z, |bx, bz| self.dry_foliage_color_at(bx, y, bz))
    }

    fn water_tint(&self, x: i32, y: i32, z: i32) -> [f32; 3] {
        if let Some(color) = self.uniform_tints.as_ref().map(|u| u.water) {
            return color;
        }
        if self.tint_biome.is_some() {
            return self.water_color_at(x, y, z);
        }
        blend_color(x, z, |bx, bz| self.water_color_at(bx, y, bz))
    }

    /// The block's light levels; a column without light data reads as open
    /// sky.
    fn get_light(&self, x: i32, y: i32, z: i32) -> LightLevels {
        let levels = || {
            let lx = x.rem_euclid(16);
            let lz = z.rem_euclid(16);
            match self
                .neighbour_slot(x.div_euclid(16), z.div_euclid(16))
                .and_then(|slot| self.light[slot].as_ref())
            {
                Some(light) => {
                    LightLevels::new(
                        light.get_sky_light(lx, y, lz),
                        light.get_block_light(lx, y, lz),
                    )
                    .0
                }
                None => LightLevels::new(15, 0).0,
            }
        };
        LightLevels(
            self.light_levels
                .as_ref()
                .and_then(|cache| cache.get_or_insert_with([x, y, z], levels))
                .unwrap_or_else(levels),
        )
    }
}

/// Whether a section provably emits nothing: every block is hidden once
/// enclosed, and every block touching it from outside occludes. `at` reads
/// section-relative coordinates.
fn section_hidden(registry: BlockRenderView<'_>, at: impl Fn(i32, i32, i32) -> BlockState) -> bool {
    let occludes = |x, y, z| registry.occludes_neighbor(at(x, y, z));
    let border_occludes = (0..16).all(|a| {
        (0..16).all(|b| {
            occludes(-1, a, b)
                && occludes(16, a, b)
                && occludes(a, -1, b)
                && occludes(a, 16, b)
                && occludes(a, b, -1)
                && occludes(a, b, 16)
        })
    });
    border_occludes
        && (0..16)
            .all(|y| (0..16).all(|z| (0..16).all(|x| registry.hidden_when_enclosed(at(x, y, z)))))
}

fn mesh_chunk_snapshot(
    snapshot: &mut ChunkStoreSnapshot,
    pos: ChunkPos,
    registry: BlockRenderView<'_>,
    uv_map: &AtlasUVMap,
    lod: u32,
    sections_to_mesh: std::ops::Range<i32>,
    pool: &BufferPool,
) -> ChunkMeshData {
    let mut logged_missing: std::collections::HashSet<&'static str> =
        std::collections::HashSet::new();

    let step = 1i32 << lod;

    let min_y = snapshot.min_y();
    let max_y = min_y + snapshot.height() as i32;
    let world_x = pos.x * 16;
    let world_z = pos.z * 16;

    let section_count = ((max_y - min_y) / 16).max(0);
    // Clamp the request; only these sections are meshed.
    let range = sections_to_mesh.start.max(0)..sections_to_mesh.end.min(section_count);
    let by_start = min_y + range.start * 16;
    let by_end = min_y + range.end * 16;

    snapshot.blocks = Some(BlockSlice::build(
        snapshot.columns(),
        pos,
        min_y,
        by_start..by_end,
    ));
    snapshot.climates = Some(ClimateCache::new(pos, by_start..by_end));
    // Eternal: one biome all round skips the per-face blend.
    let uniform = uniform_tints::UniformTints::of_column(
        snapshot,
        pos,
        by_start..by_end,
        super::mesh_options::biome_blend(),
    );
    snapshot.uniform_tints = uniform;
    snapshot.light_levels = Some(LazyGrid::new(GridBox::bordered_column(
        pos,
        by_start..by_end,
    )));
    let snapshot = &*snapshot;
    let slice = snapshot.blocks.as_ref().expect("built above");

    // One section at a time, so a worker holds one sink's buffers, not a
    // column's.
    let mut visibility = Vec::with_capacity(range.len());
    let mut sections = Vec::new();
    let mut sink = MeshSink {
        vertices: pool.take_scratch(),
        solid: pool.take_indices(),
        solid_variants: uv_map.solid_variants(),
        ..MeshSink::default()
    };
    for si in range.clone() {
        let section_y = min_y + si * 16;
        let at = slice.section_reader([world_x, section_y, world_z]);
        if lod > 0 {
            // LOD > 0 (distant): treat as fully see-through. Cave culling is a
            // near-field win; the long-range pass is deferred.
            visibility.push((si, VisibilitySet::all()));
        } else {
            visibility.push((
                si,
                compute_visibility(|x, y, z| {
                    registry.is_opaque_full_cube(at(x as i32, y as i32, z as i32))
                }),
            ));
            if section_hidden(registry, &at) {
                continue;
            }
        }
        let mut local_z = 0i32;
        while local_z < 16 {
            let mut local_x = 0i32;
            while local_x < 16 {
                let bx = world_x + local_x;
                let bz = world_z + local_z;

                let mut by = section_y;
                while by < section_y + 16 {
                    let mut state = at(local_x, by - section_y, local_z);
                    let mut kind = snapshot
                        .block_state_table
                        .block_state_data(state)
                        .render()
                        .mesh_kind;
                    // Checks for non air block in the cube region to represent
                    // the area if the picked block is air
                    if lod > 0 && matches!(kind, MeshKind::Air) {
                        for try_y in (by + 1)..(by + step) {
                            let s = at(local_x, try_y - section_y, local_z);
                            let k = snapshot
                                .block_state_table
                                .block_state_data(s)
                                .render()
                                .mesh_kind;
                            if !matches!(k, MeshKind::Air) {
                                state = s;
                                kind = k;
                                break;
                            }
                        }
                    }

                    let block_state_data = snapshot.block_state_table.block_state_data(state);
                    // `SectionCompiler.compileSections`: a block's fluid,
                    // kelp's and a waterlogged block's alike, then its model.
                    let fluid_mesh = if lod == 0 {
                        fluid_mesh_kind(block_state_data.fluid().kind)
                    } else {
                        None
                    };
                    if matches!(kind, MeshKind::Air) && fluid_mesh.is_none() {
                        by += step;
                        continue;
                    }
                    // [`section_hidden`] for one block: all its quads are
                    // culled, which is most of what lies underground.
                    if lod == 0
                        && registry.hidden_when_enclosed(state)
                        && Direction::VALUES.iter().all(|direction| {
                            let [dx, dy, dz] = direction.offset();
                            registry.occludes_neighbor(at(
                                local_x + dx,
                                by - section_y + dy,
                                local_z + dz,
                            ))
                        })
                    {
                        by += step;
                        continue;
                    }

                    // Section-local base (matching the origin buffer.rs
                    // derives), so vertex positions never pass through absolute
                    // f32 world space.
                    let block_pos = [
                        (bx - world_x) as f32,
                        (by - section_y) as f32,
                        (bz - world_z) as f32,
                    ];
                    let model_offset = block_state_data.block_position_offset(bx, bz);
                    let model_pos =
                        (glam::Vec3::from(block_pos) + model_offset.as_vec3()).to_array();

                    // The fluid's vertices, then the model's from
                    // `model_start`.
                    let first_vertex = sink.vertices.len();
                    let mut model_start = first_vertex;
                    if lod > 0 {
                        emit_lod_cube(
                            &mut sink, block_pos, state, snapshot, registry, uv_map, bx, by, bz,
                            step,
                        );
                        if matches!(kind, MeshKind::Water | MeshKind::Lava) {
                            model_start = sink.vertices.len();
                        }
                    } else {
                        if let Some(fluid_kind) = fluid_mesh {
                            emit_fluid(
                                &mut sink, fluid_kind, block_pos, state, snapshot, uv_map, bx, by,
                                bz,
                            );
                            model_start = sink.vertices.len();
                        }
                        if matches!(kind, MeshKind::Solid)
                            && !emit_block_model(
                                &mut sink,
                                model_pos,
                                state,
                                ModelSeed::At([bx, by, bz]),
                                snapshot,
                                registry,
                                uv_map,
                                bx,
                                by,
                                bz,
                            )
                        {
                            let id = block_state_data.id();
                            if logged_missing.insert(id) {
                                tracing::warn!("Missing model: {id}");
                            }
                        }
                    }
                    // Eternal: the block state a shader pack looks its
                    // `mc_Entity` up by; a fluid's quads take the fluid's
                    // legacy block, as Iris does.
                    if model_start > first_vertex {
                        let fluid = snapshot
                            .block_state_table
                            .fluid_block(block_state_data.fluid())
                            .id();
                        for vertex in &mut sink.vertices[first_vertex..model_start] {
                            vertex.block = fluid;
                        }
                    }
                    let block = state.id();
                    for vertex in &mut sink.vertices[model_start..] {
                        vertex.block = block;
                    }
                    by += step;
                }
                local_x += step;
            }
            local_z += step;
        }
        let camera = (snapshot.camera
            - glam::DVec3::new(world_x.into(), section_y.into(), world_z.into()))
        .as_vec3()
        .to_array();
        if let Some(section) = sink.finish(si, camera) {
            sections.push(section);
        }
    }
    pool.recycle_scratch(sink.vertices);
    pool.recycle_indices(sink.solid);

    ChunkMeshData {
        pos,
        min_y,
        sections,
        replaced: range,
        incarnation: 0,
        content_gen: 0,
        upload_epoch: 0,
        sorted_for: snapshot.camera,
        visibility,
        timing: None,
        queue_ms: 0.0,
        mesh_ms: 0.0,
    }
}

/// A block's model: its baked variant, multipart quads or plain cube, else
/// the missing cube, in which case it returns `false`.
// Inlined: a call here costs the chunk mesher ~3%.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn emit_block_model(
    sink: &mut MeshSink,
    model_pos: [f32; 3],
    state: pomme_block::BlockState,
    seed: ModelSeed,
    snapshot: &ChunkStoreSnapshot,
    registry: BlockRenderView<'_>,
    uv_map: &AtlasUVMap,
    bx: i32,
    by: i32,
    bz: i32,
) -> bool {
    // Eternal: connected textures; `None` for nearly every block.
    let ctm = uv_map.ctm().block(registry, state);
    // Eternal: Better Grass; `None` for nearly every block.
    let better = uv_map.better_grass().block(registry, state);
    if let Some(baked) = registry.get_baked_model(state, seed) {
        emit_quads(
            sink,
            model_pos,
            state,
            baked.quads.iter(),
            snapshot,
            uv_map,
            ctm.as_ref(),
            better.as_ref(),
            bx,
            by,
            bz,
        );
    } else if let Some(quads) = registry.get_multipart_quads(state, seed) {
        emit_quads(
            sink,
            model_pos,
            state,
            quads.iter().copied(),
            snapshot,
            uv_map,
            ctm.as_ref(),
            better.as_ref(),
            bx,
            by,
            bz,
        );
    } else if snapshot
        .block_state_table
        .block_state_data(state)
        .id()
        .ends_with("_sign")
    {
        // A sign with no block model (assets from before 26.2) is the
        // block-entity pipeline's to draw.
    } else if let Some(textures) = registry.get_textures(state) {
        emit_cube_faces(
            sink, model_pos, state, textures, snapshot, uv_map, bx, by, bz,
        );
    } else {
        emit_missing_cube(sink, model_pos, snapshot, uv_map, bx, by, bz);
        return false;
    }
    // Eternal: better snow lays a snow layer under a plant beside snow.
    if let Some(better) = &better
        && let Some(region) =
            better.snow_under([bx, by, bz], &|[x, y, z]| snapshot.get_block_state(x, y, z))
    {
        let offset = snapshot
            .block_state_table
            .block_state_data(state)
            .block_position_offset(bx, bz)
            .as_vec3();
        let (mut positions, uvs) = cube_face_geometry(Direction::Up);
        for position in &mut positions {
            position[1] = 2.0 / 16.0;
        }
        let lights = quad_light(
            snapshot,
            false,
            [bx, by, bz],
            &positions,
            Some(Direction::Up),
            Some(Direction::Up),
            None,
            0,
        );
        emit_face(
            sink,
            (glam::Vec3::from(model_pos) - offset).to_array(),
            &positions,
            Some(Direction::Up),
            &uvs,
            lights,
            region,
            PACKED_WHITE_SHIFTED,
        );
    }
    true
}

/// Vanilla `ModelBlockRenderer.tesselateBlock`'s choice: smooth lighting
/// unless the block gives off light or its model (the first part, for a
/// multipart) opts out of ambient occlusion.
fn smooth_lighting(
    snapshot: &ChunkStoreSnapshot,
    state: BlockState,
    ambient_occlusion: bool,
) -> bool {
    // Eternal: Smooth Lighting can be off.
    ambient_occlusion
        && super::mesh_options::smooth_lighting()
        && snapshot
            .block_state_table
            .block_state_data(state)
            .light_props()
            .emission
            == 0
}

/// One quad's vertex light, through [`block_lighter`]: smooth, or flat from
/// its culled neighbour ([`neighbour_light`]).
#[allow(clippy::too_many_arguments)]
fn quad_light(
    snapshot: &ChunkStoreSnapshot,
    smooth: bool,
    [bx, by, bz]: [i32; 3],
    positions: &[[f32; 3]; 4],
    direction: Option<Direction>,
    shade_face: Option<Direction>,
    cullface: Option<Direction>,
    emission: u8,
) -> [VertexLight; 4] {
    let quad = block_lighter::Quad {
        positions,
        direction: direction.unwrap_or(Direction::Up),
        shade_face,
        emission,
    };
    let shade = |face| snapshot.shade(face);
    if smooth {
        return block_lighter::ambient_occlusion(snapshot, shade, [bx, by, bz], &quad);
    }
    let culled = cullface.map(|dir| neighbour_light(snapshot, [bx, by, bz], dir));
    block_lighter::flat(snapshot, shade, [bx, by, bz], &quad, culled)
}

/// The light a flat face toward `dir` takes: its neighbour's levels, read
/// with the block's own state, as vanilla's `tesselateFlat` does.
fn neighbour_light(snapshot: &ChunkStoreSnapshot, pos: [i32; 3], dir: Direction) -> LightLevels {
    let at = block_lighter::offset(pos, dir.offset());
    block_lighter::light_coords_of(snapshot.state_data(pos), snapshot, at)
}

/// A baked model's or multipart's quads, culled against their neighbours.
#[allow(clippy::too_many_arguments)]
fn emit_quads<'q>(
    sink: &mut MeshSink,
    block_pos: [f32; 3],
    state: pomme_block::BlockState,
    quads: impl Iterator<Item = &'q eternal_bake::model::BakedQuad> + Clone,
    snapshot: &ChunkStoreSnapshot,
    uv_map: &AtlasUVMap,
    ctm: Option<&super::ctm::BlockCtm<'_>>,
    better: Option<&super::better_grass::BlockBetter<'_>>,
    bx: i32,
    by: i32,
    bz: i32,
) {
    let first_ao = quads
        .clone()
        .next()
        .is_some_and(|quad| quad.ambient_occlusion);
    let smooth = smooth_lighting(snapshot, state, first_ao);
    let data = snapshot.block_state_table.block_state_data(state);
    // Eternal: Fast leaves are opaque.
    sink.force_solid = super::mesh_options::fast_leaves() && data.is_leaves();
    // A block's quads nearly all share one tint, and each costs a biome blend.
    let mut last_tint = (Tint::None, PACKED_WHITE_SHIFTED);
    for quad in quads {
        if quad
            .cullface
            .is_some_and(|cullface| !snapshot.face_shown_of(data, [bx, by, bz], cullface))
        {
            continue;
        }

        let mut region = uv_map.region(quad.texture);
        let direction = direction_from_positions(&quad.positions);
        // Eternal: better grass shows a side's top texture.
        let mut quad_tint = quad.tint;
        if let Some(better) = better {
            match better.face(quad.texture, direction, [bx, by, bz], &|[x, y, z]| {
                snapshot.get_block_state(x, y, z)
            }) {
                super::better_grass::Face::Keep => {}
                super::better_grass::Face::Skip => continue,
                super::better_grass::Face::Replace(top, top_tint) => {
                    region = top;
                    quad_tint = top_tint;
                }
            }
        }
        if quad_tint != last_tint.0 {
            last_tint = (
                quad_tint,
                tint_color(quad_tint, snapshot, state, bx, by, bz),
            );
        }
        let tint = last_tint.1;
        // Eternal: stacked connected panes leave out the edge between them.
        if let Some(ctm) = ctm
            && ctm.hides_edge(direction, quad.cullface, [bx, by, bz], &|[x, y, z]| {
                snapshot.get_block_state(x, y, z)
            })
        {
            continue;
        }
        // Eternal: connected textures pick the face's tile from its
        // neighbours.
        if let Some(ctm) = ctm
            && let Some(connected) = ctm.region(
                quad.texture,
                &quad.positions,
                &quad.uvs,
                direction,
                quad.cullface,
                [bx, by, bz],
                &|[x, y, z]| snapshot.get_block_state(x, y, z),
                &|[x, y, z]| snapshot.get_biome(x, y, z),
            )
        {
            region = connected;
        }
        let lights = quad_light(
            snapshot,
            smooth,
            [bx, by, bz],
            &quad.positions,
            direction,
            quad.shade_face,
            quad.cullface,
            quad.emission,
        );
        // Eternal: the end of a connected pane wall shows the glass frame.
        let uvs = ctm
            .and_then(|ctm| {
                ctm.pane_end_uvs(
                    quad.texture,
                    &quad.positions,
                    &quad.uvs,
                    direction,
                    quad.cullface,
                )
            })
            .unwrap_or(quad.uvs);
        emit_face(
            sink,
            block_pos,
            &quad.positions,
            direction,
            &uvs,
            lights,
            region,
            tint,
        );
        // Eternal: overlay rules and emissive sprites draw over the face.
        if let Some(ctm) = ctm {
            ctm_extras::emit(
                sink,
                ctm,
                block_pos,
                quad,
                direction,
                &uvs,
                lights,
                snapshot,
                state,
                [bx, by, bz],
            );
        }
    }
    sink.force_solid = false;
}

#[allow(clippy::too_many_arguments)]
fn emit_cube_faces(
    sink: &mut MeshSink,
    block_pos: [f32; 3],
    state: BlockState,
    textures: &eternal_bake::render_assets::FaceTextures,
    snapshot: &ChunkStoreSnapshot,
    uv_map: &AtlasUVMap,
    bx: i32,
    by: i32,
    bz: i32,
) {
    let tint = tint_color(textures.tint, snapshot, state, bx, by, bz);
    let smooth = smooth_lighting(snapshot, state, true);
    let data = snapshot.block_state_table.block_state_data(state);
    // Eternal: Fast leaves are opaque.
    sink.force_solid = super::mesh_options::fast_leaves() && data.is_leaves();

    for (i, dir) in CUBE_FACE_DIRS.iter().enumerate() {
        if !snapshot.face_shown_of(data, [bx, by, bz], *dir) {
            continue;
        }

        let face_tex = match i {
            0 => &textures.top,
            1 => &textures.bottom,
            2 => &textures.north,
            3 => &textures.south,
            4 => &textures.east,
            _ => &textures.west,
        };
        let region = uv_map.get_region(face_tex);
        let (positions, uvs) = cube_face_geometry(*dir);
        let direction = direction_from_positions(&positions);
        let lights = quad_light(
            snapshot,
            smooth,
            [bx, by, bz],
            &positions,
            direction,
            Some(*dir),
            Some(*dir),
            0,
        );

        let is_side = i >= 2;
        if let Some(overlay) = textures.side_overlay.as_deref().filter(|_| is_side) {
            emit_face(
                sink,
                block_pos,
                &positions,
                direction,
                &uvs,
                lights,
                region,
                PACKED_WHITE_SHIFTED,
            );
            let overlay_region = uv_map.get_region(overlay);
            emit_face(
                sink,
                block_pos,
                &positions,
                direction,
                &uvs,
                lights,
                overlay_region,
                tint,
            );
        } else {
            let is_tinted =
                !matches!(textures.tint, Tint::None) && (textures.side_overlay.is_none() || i == 0);
            let face_tint = if is_tinted {
                tint
            } else {
                PACKED_WHITE_SHIFTED
            };
            emit_face(
                sink, block_pos, &positions, direction, &uvs, lights, region, face_tint,
            );
        }
    }
    sink.force_solid = false;
}

// TODO: biome-based water color

const MAX_FLUID_HEIGHT: f32 = 8.0 / 9.0;
/// `FluidRenderer`'s `offs` anti-z-fighting inset.
const FLUID_INSET: f32 = 0.001;

/// A block's occlusion shape on one of its faces (vanilla
/// `BlockStateBase.getFaceOcclusionShape`): the full face, nothing, or the
/// generated 16x16 mask.
enum FaceShape {
    Full,
    Empty,
    Mask(&'static FaceMask),
}

fn face_occlusion_shape(block_state_data: &BlockStateData, direction: Direction) -> FaceShape {
    match block_state_data.render().face_cover(direction) {
        FaceCover::Full => FaceShape::Full,
        FaceCover::Empty => FaceShape::Empty,
        FaceCover::Partial => {
            let masks = block_state_data
                .light_props()
                .face_occlusion
                .expect("a partial cover comes from the masks");
            FaceShape::Mask(&masks[direction as usize])
        }
    }
}

/// Vanilla `Block.shouldRenderFace`: a quad facing `direction` is drawn
/// unless the neighbour's facing occlusion shape covers it, or the block
/// skips rendering against its own kind (`skipRendering`).
// TODO: `IronBarsBlock.skipRendering` (panes and bars hide the edge strip
// against a connected neighbour of their kind).
/// Eternal: leaf culling (More Culling's depth mode). A leaf face looking
/// into the canopy goes once this many leaves lie in front of it, so from any
/// side the outer layers draw as vanilla's do, see-through gaps and all, and
/// only faces buried behind them are skipped.
pub const LEAF_CULL_DEPTH: i32 = 3;

pub fn should_render_face(
    block_state_data: &BlockStateData,
    neighbour: &BlockStateData,
    direction: Direction,
) -> bool {
    let occluder = match face_occlusion_shape(neighbour, direction.opposite()) {
        FaceShape::Full => return false,
        FaceShape::Empty => None,
        FaceShape::Mask(mask) => Some(mask),
    };
    if block_state_data.culls_same(direction) && block_state_data.id() == neighbour.id() {
        return false;
    }
    // Eternal: panes and bars hide the faces they join each other by.
    if std::ptr::eq(block_state_data.id(), neighbour.id())
        && super::ctm::panes::joined_bars_hide(block_state_data, neighbour, direction)
    {
        return false;
    }
    match (face_occlusion_shape(block_state_data, direction), occluder) {
        (FaceShape::Mask(shape), Some(occluder)) => shape
            .iter()
            .zip(occluder)
            .any(|(own, theirs)| own & !theirs != 0),
        _ => true,
    }
}

/// The mesh a fluid draws as, if any.
fn fluid_mesh_kind(kind: FluidKind) -> Option<MeshKind> {
    match kind {
        FluidKind::Water => Some(MeshKind::Water),
        FluidKind::Lava => Some(MeshKind::Lava),
        FluidKind::Empty => None,
    }
}

fn same_fluid(block_state_data: &BlockStateData, kind: FluidKind) -> bool {
    block_state_data.fluid().kind == kind
}

/// Vanilla `FluidRenderer.isFaceOccludedByState` over the generated 16x16
/// face masks; on side faces the fluid box covers rows `0..height`.
fn fluid_face_occluded_by_state(
    block_state_data: &BlockStateData,
    direction: Direction,
    height: f32,
) -> bool {
    let rows = match direction {
        // `Shapes.blockOccludes` needs the fluid box to reach the top boundary.
        Direction::Up if (height - 1.0).abs() > 1.0e-7 => return false,
        Direction::Up | Direction::Down => 16,
        _ => ((height.clamp(0.0, 1.0) * 16.0).ceil() as usize).min(16),
    };
    match face_occlusion_shape(block_state_data, direction.opposite()) {
        FaceShape::Full => true,
        FaceShape::Empty => false,
        FaceShape::Mask(mask) => mask[..rows].iter().all(|&row| row == 0xFFFF),
    }
}

fn fluid_face_occluded_by_self(block_state_data: &BlockStateData, direction: Direction) -> bool {
    fluid_face_occluded_by_state(block_state_data, direction.opposite(), 1.0)
}

fn fluid_render_height(
    snapshot: &ChunkStoreSnapshot,
    kind: FluidKind,
    x: i32,
    y: i32,
    z: i32,
) -> f32 {
    let state = snapshot.get_block_state(x, y, z);
    let block_state_data = snapshot.block_state_table.block_state_data(state);
    let state_fluid = block_state_data.fluid();
    if state_fluid.kind == kind {
        if same_fluid(
            snapshot
                .block_state_table
                .block_state_data(snapshot.get_block_state(x, y + 1, z)),
            kind,
        ) {
            1.0
        } else {
            state_fluid.height()
        }
    } else if !block_state_data.legacy_solid() {
        0.0
    } else {
        -1.0
    }
}

fn add_weighted_fluid_height(sum: &mut f32, weight: &mut f32, height: f32) {
    if height >= 0.8 {
        *sum += height * 10.0;
        *weight += 10.0;
    } else if height >= 0.0 {
        *sum += height;
        *weight += 1.0;
    }
}

/// `FluidRenderer.calculateAverageHeight`; `corner` is only sampled when a
/// side neighbor holds fluid.
fn average_fluid_corner_height(
    height_self: f32,
    height2: f32,
    height1: f32,
    corner: impl FnOnce() -> f32,
) -> f32 {
    if height1 >= 1.0 || height2 >= 1.0 {
        return 1.0;
    }
    let mut sum = 0.0;
    let mut weight = 0.0;
    if height1 > 0.0 || height2 > 0.0 {
        let corner = corner();
        if corner >= 1.0 {
            return 1.0;
        }
        add_weighted_fluid_height(&mut sum, &mut weight, corner);
    }
    add_weighted_fluid_height(&mut sum, &mut weight, height_self);
    add_weighted_fluid_height(&mut sum, &mut weight, height1);
    add_weighted_fluid_height(&mut sum, &mut weight, height2);
    debug_assert!(weight > 0.0);
    sum / weight
}

/// Corner heights in `FluidRenderer` order (north-west, south-west,
/// south-east, north-east), before [`FLUID_INSET`].
fn fluid_corner_heights(
    snapshot: &ChunkStoreSnapshot,
    kind: FluidKind,
    bx: i32,
    by: i32,
    bz: i32,
) -> [f32; 4] {
    let height = |x, z| fluid_render_height(snapshot, kind, x, by, z);
    let self_height = height(bx, bz);
    if self_height >= 1.0 {
        return [1.0; 4];
    }
    let (north, south) = (height(bx, bz - 1), height(bx, bz + 1));
    let (west, east) = (height(bx - 1, bz), height(bx + 1, bz));
    [
        (north, west, -1, -1),
        (south, west, -1, 1),
        (south, east, 1, 1),
        (north, east, 1, -1),
    ]
    .map(|(height2, height1, dx, dz)| {
        average_fluid_corner_height(self_height, height2, height1, || height(bx + dx, bz + dz))
    })
}

/// A `kind` fluid's model and tint; `None` for anything but a fluid.
fn fluid_model_tint(
    kind: MeshKind,
    snapshot: &ChunkStoreSnapshot,
    bx: i32,
    by: i32,
    bz: i32,
) -> Option<(&'static FluidModel, u32)> {
    let model = FluidModel::of(match kind {
        MeshKind::Water => FluidKind::Water,
        MeshKind::Lava => FluidKind::Lava,
        MeshKind::Air | MeshKind::Solid => return None,
    })?;
    let tint = if model.water_tint {
        pack_tint_shifted(snapshot.water_tint(bx, by, bz))
    } else {
        PACKED_WHITE_SHIFTED
    };
    Some((model, tint))
}

/// `FluidRenderer`'s side UVs: the sprite's top-left quarter, cut at the
/// corner heights `top0` and `top3` of [`face_positions`]' vertices 0 and 3.
/// Vanilla's `u0` corner (`x0`, `z0`) is vertex 3.
fn fluid_side_uvs(top0: f32, top3: f32) -> [[f32; 2]; 4] {
    let v = |top: f32| (1.0 - top) * 0.5;
    [[0.5, v(top0)], [0.5, 0.5], [0.0, 0.5], [0.0, v(top3)]]
}

/// `FluidRenderer`'s top-face UVs for a flowing surface: the flowing
/// texture's middle, turned to the flow's heading. Vertex order is north-west,
/// south-west, south-east, north-east.
fn flowing_top_uvs(flow: glam::DVec3) -> [[f32; 2]; 4] {
    let angle = flow.z.atan2(flow.x) as f32 - std::f32::consts::FRAC_PI_2;
    let s = angle.sin() * 0.25;
    let c = angle.cos() * 0.25;
    [
        [0.5 + (-c - s), 0.5 + (-c + s)],
        [0.5 + (-c + s), 0.5 + (c + s)],
        [0.5 + (c + s), 0.5 + (c - s)],
        [0.5 + (c - s), 0.5 + (-c - s)],
    ]
}

#[allow(clippy::too_many_arguments)]
fn block_face_tex_tint(
    state: pomme_block::BlockState,
    dir: Direction,
    uv_map: &AtlasUVMap,
    snapshot: &ChunkStoreSnapshot,
    registry: BlockRenderView<'_>,
    bx: i32,
    by: i32,
    bz: i32,
) -> (AtlasRegion, u32) {
    let kind = snapshot
        .block_state_table
        .block_state_data(state)
        .render()
        .mesh_kind;
    match fluid_model_tint(kind, snapshot, bx, by, bz) {
        Some((model, tint)) => (uv_map.get_region(model.still), tint),
        None => {
            if let Some(textures) = registry.get_textures(state) {
                let tint = tint_color(textures.tint, snapshot, state, bx, by, bz);
                let tex_name = match dir {
                    Direction::Up => &textures.top,
                    Direction::Down => &textures.bottom,
                    Direction::North => &textures.north,
                    Direction::South => &textures.south,
                    Direction::East => &textures.east,
                    Direction::West => &textures.west,
                };
                (uv_map.get_region(tex_name), tint)
            } else {
                (uv_map.get_region(""), MISSING_TINT)
            }
        }
    }
}

/// Eternal: whether [`emit_fluid`] could draw any face of the fluid at
/// `bx, by, bz`. It errs only towards yes: each face it rules out is one
/// `emit_fluid` skips whatever the fluid's heights, so the inside of a sea,
/// or water against stone, draws as before without working out its tint,
/// corner heights and light.
fn fluid_may_show(
    snapshot: &ChunkStoreSnapshot,
    state: pomme_block::BlockState,
    bx: i32,
    by: i32,
    bz: i32,
) -> bool {
    let table = snapshot.block_state_table;
    let data = table.block_state_data(state);
    let kind = data.fluid().kind;
    CUBE_FACE_DIRS.iter().any(|&dir| {
        let [dx, dy, dz] = dir.offset();
        let neighbour = table.block_state_data(snapshot.get_block_state(bx + dx, by + dy, bz + dz));
        if same_fluid(neighbour, kind) {
            return false;
        }
        match dir {
            // Hidden only by a full-height surface under a covering block.
            Direction::Up => true,
            Direction::Down => {
                !fluid_face_occluded_by_self(data, dir)
                    && !fluid_face_occluded_by_state(neighbour, dir, MAX_FLUID_HEIGHT)
            }
            // A full neighbour hides a side of any height.
            _ => {
                !fluid_face_occluded_by_self(data, dir)
                    && !matches!(
                        face_occlusion_shape(neighbour, dir.opposite()),
                        FaceShape::Full
                    )
            }
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn emit_fluid(
    sink: &mut MeshSink,
    kind: MeshKind,
    block_pos: [f32; 3],
    state: pomme_block::BlockState,
    snapshot: &ChunkStoreSnapshot,
    uv_map: &AtlasUVMap,
    bx: i32,
    by: i32,
    bz: i32,
) {
    // Eternal: most of a sea's water shows no face; skip its tint, heights
    // and light.
    if !fluid_may_show(snapshot, state, bx, by, bz) {
        return;
    }
    let Some((model, tint)) = fluid_model_tint(kind, snapshot, bx, by, bz) else {
        return;
    };
    let still_region = uv_map.get_region(model.still);
    let flowing_region = uv_map.get_region(model.flowing);
    // TODO: vanilla `FluidRenderer`'s per-face light positions.
    let fluid_light = block_lighter::light_coords(snapshot, [bx, by, bz])
        .max(block_lighter::light_coords(snapshot, [bx, by + 1, bz]));

    // Water is translucent (separate blended pass); lava is opaque.
    let MeshSink {
        vertices,
        solid,
        translucent,
        ..
    } = sink;
    let indices = if matches!(kind, MeshKind::Water) {
        translucent
    } else {
        solid
    };

    let block_state_table = snapshot.block_state_table;
    let block_state_data = block_state_table.block_state_data(state);
    let fluid_kind = block_state_data.fluid().kind;
    debug_assert!(matches!(fluid_kind, FluidKind::Water | FluidKind::Lava));
    let above = snapshot.get_block_state(bx, by + 1, bz);
    let below = snapshot.get_block_state(bx, by - 1, bz);

    // The occlusion test sees the surface before the top face's inset.
    let mut heights = fluid_corner_heights(snapshot, fluid_kind, bx, by, bz);
    let min_top = heights.iter().copied().fold(1.0_f32, f32::min);
    let render_up = !same_fluid(block_state_table.block_state_data(above), fluid_kind)
        && !fluid_face_occluded_by_state(
            block_state_table.block_state_data(above),
            Direction::Up,
            min_top,
        );
    let render_down = !same_fluid(block_state_table.block_state_data(below), fluid_kind)
        && !fluid_face_occluded_by_self(block_state_data, Direction::Down)
        && !fluid_face_occluded_by_state(
            block_state_table.block_state_data(below),
            Direction::Down,
            MAX_FLUID_HEIGHT,
        );
    let bottom_offset = if render_down { FLUID_INSET } else { 0.0 };

    if render_up {
        for height in &mut heights {
            *height -= FLUID_INSET;
        }
    }
    let [north_west, south_west, south_east, north_east] = heights;

    for dir in &CUBE_FACE_DIRS {
        let offset = dir.offset();
        let neighbor = snapshot.get_block_state(bx + offset[0], by + offset[1], bz + offset[2]);

        if same_fluid(block_state_table.block_state_data(neighbor), fluid_kind) {
            continue;
        }

        let (mut positions, mut uvs) = cube_face_geometry(*dir);
        let mut region = still_region;
        let light = [VertexLight::flat(snapshot.cardinal_lighting.by_face(*dir), fluid_light); 4];
        match dir {
            Direction::Up => {
                if !render_up {
                    continue;
                }
                positions[0][1] = north_west;
                positions[1][1] = south_west;
                positions[2][1] = south_east;
                positions[3][1] = north_east;
                let flow = fluid_flow(
                    |x, y, z| snapshot.get_block_state(x, y, z),
                    block_state_table,
                    &snapshot.block_tags,
                    block_state_data.fluid(),
                    [bx, by, bz],
                );
                if flow.x != 0.0 || flow.z != 0.0 {
                    region = flowing_region;
                    uvs = flowing_top_uvs(flow);
                }

                emit_face_into(
                    vertices,
                    indices,
                    block_pos,
                    &positions,
                    direction_from_positions(&positions),
                    &uvs,
                    light,
                    region,
                    tint,
                );

                // TODO: gate on `FluidState.shouldRenderBackwardUpFace`.
                let rev_positions = [positions[0], positions[3], positions[2], positions[1]];
                let rev_uvs = [uvs[0], uvs[3], uvs[2], uvs[1]];
                emit_face_into(
                    vertices,
                    indices,
                    block_pos,
                    &rev_positions,
                    direction_from_positions(&rev_positions),
                    &rev_uvs,
                    light,
                    region,
                    tint,
                );
                continue;
            }
            Direction::Down => {
                if !render_down {
                    continue;
                }
                for p in &mut positions {
                    p[1] = bottom_offset;
                }
            }
            _ => {
                // (top of vertex 0, top of vertex 3, inset axis, inset plane)
                let (top0, top3, axis, plane) = match dir {
                    Direction::North => (north_east, north_west, 2, FLUID_INSET),
                    Direction::South => (south_west, south_east, 2, 1.0 - FLUID_INSET),
                    Direction::West => (north_west, south_west, 0, FLUID_INSET),
                    _ => (south_east, north_east, 0, 1.0 - FLUID_INSET),
                };
                if fluid_face_occluded_by_self(block_state_data, *dir)
                    || fluid_face_occluded_by_state(
                        block_state_table.block_state_data(neighbor),
                        *dir,
                        top0.max(top3),
                    )
                {
                    continue;
                }
                positions[0][1] = top0;
                positions[1][1] = bottom_offset;
                positions[2][1] = bottom_offset;
                positions[3][1] = top3;
                // The flowing texture, or the overlay against a
                // half-transparent block or leaves.
                let neighbor_data = block_state_table.block_state_data(neighbor);
                region = match model.overlay {
                    Some(overlay)
                        if neighbor_data.is_half_transparent() || neighbor_data.is_leaves() =>
                    {
                        uv_map.get_region(overlay)
                    }
                    _ => flowing_region,
                };
                // TODO: vanilla also draws the side's back face, except with
                // the overlay.
                uvs = fluid_side_uvs(top0, top3);
                for p in &mut positions {
                    p[axis] = plane;
                }
            }
        }

        emit_face_into(
            vertices,
            indices,
            block_pos,
            &positions,
            direction_from_positions(&positions),
            &uvs,
            light,
            region,
            tint,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_lod_cube(
    sink: &mut MeshSink,
    block_pos: [f32; 3],
    state: pomme_block::BlockState,
    snapshot: &ChunkStoreSnapshot,
    registry: BlockRenderView<'_>,
    uv_map: &AtlasUVMap,
    bx: i32,
    by: i32,
    bz: i32,
    step: i32,
) {
    let block_state_table = snapshot.block_state_table;
    let block_state_data = block_state_table.block_state_data(state);
    let is_fluid = matches!(
        block_state_data.render().mesh_kind,
        MeshKind::Water | MeshKind::Lava
    );
    // We have to do this otherwise there becomes a visible seam at the LOD
    // border
    let fluid_top = if is_fluid {
        let state_fluid = block_state_data.fluid();
        let above = snapshot.get_block_state(bx, by + 1, bz);
        if same_fluid(block_state_table.block_state_data(above), state_fluid.kind) {
            1.0
        } else {
            state_fluid.height()
        }
    } else {
        1.0
    };

    for dir in &CUBE_FACE_DIRS {
        let offset = dir.offset();
        let nx = bx + offset[0] * step;
        let ny = by + offset[1] * step;
        let nz = bz + offset[2] * step;
        let neighbor = snapshot.get_block_state(nx, ny, nz);
        if registry.occludes_neighbor(neighbor) {
            continue;
        }
        if is_fluid
            && matches!(
                block_state_table
                    .block_state_data(neighbor)
                    .render()
                    .mesh_kind,
                MeshKind::Water | MeshKind::Lava
            )
        {
            continue;
        }

        let (region, tint) =
            block_face_tex_tint(state, *dir, uv_map, snapshot, registry, bx, by, bz);
        let region = sink.sprite_for(region);

        let (positions, uvs) = cube_face_geometry(*dir);
        let light = VertexLight::flat(
            snapshot.cardinal_lighting.by_face(*dir),
            block_lighter::light_coords_of(
                snapshot.state_data([bx, by, bz]),
                snapshot,
                [nx, ny, nz],
            ),
        );
        let s = step as f32;
        let sy = if is_fluid { fluid_top } else { s };
        let base = sink.vertices.len() as u32;
        for i in 0..4 {
            sink.vertices.push(TerrainVertex {
                block: 0,
                position: [
                    block_pos[0] + positions[i][0] * s,
                    block_pos[1] + positions[i][1] * sy,
                    block_pos[2] + positions[i][2] * s,
                ],
                sprite_uv: uvs[i],
                sprite: region.sprite,
                face: face_code(Some(*dir)),
                light,
                tint,
            });
        }
        sink.layer_for(region).1.extend_from_slice(&[
            base,
            base + 1,
            base + 2,
            base + 2,
            base + 3,
            base,
        ]);
    }
}

const MISSING_TINT: u32 = pack_tint_shifted([1.0, 0.0, 1.0]);

#[allow(clippy::too_many_arguments)]
fn emit_missing_cube(
    sink: &mut MeshSink,
    block_pos: [f32; 3],
    snapshot: &ChunkStoreSnapshot,
    uv_map: &AtlasUVMap,
    bx: i32,
    by: i32,
    bz: i32,
) {
    let missing = uv_map.missing_region();
    for dir in &CUBE_FACE_DIRS {
        if !snapshot.face_shown([bx, by, bz], *dir) {
            continue;
        }

        let (positions, uvs) = cube_face_geometry(*dir);
        let light = VertexLight::flat(
            snapshot.cardinal_lighting.by_face(*dir),
            neighbour_light(snapshot, [bx, by, bz], *dir),
        );
        let base = sink.vertices.len() as u32;
        for (pos, uv) in positions.iter().zip(uvs) {
            sink.vertices.push(TerrainVertex {
                block: 0,
                position: [
                    block_pos[0] + pos[0],
                    block_pos[1] + pos[1],
                    block_pos[2] + pos[2],
                ],
                sprite_uv: uv,
                sprite: missing.sprite,
                face: face_code(Some(*dir)),
                light,
                tint: MISSING_TINT,
            });
        }
        // The missing tile is a solid checker, so the cube goes in the solid
        // pass.
        sink.solid
            .extend_from_slice(&[base, base + 1, base + 2, base + 2, base + 3, base]);
    }
}

pub const CUBE_FACE_DIRS: [Direction; 6] = [
    Direction::Up,
    Direction::Down,
    Direction::North,
    Direction::South,
    Direction::East,
    Direction::West,
];

/// Emit a face into the index list its sprite picks ([`MeshSink::layer_for`]).
/// Fluids route explicitly via [`emit_face_into`].
#[allow(clippy::too_many_arguments)]
fn emit_face(
    sink: &mut MeshSink,
    block_pos: [f32; 3],
    positions: &[[f32; 3]; 4],
    direction: Option<Direction>,
    uvs: &[[f32; 2]; 4],
    lights: [VertexLight; 4],
    region: AtlasRegion,
    tint: u32,
) {
    let region = sink.sprite_for(region);
    let (vertices, indices) = sink.layer_for(region);
    emit_face_into(
        vertices, indices, block_pos, positions, direction, uvs, lights, region, tint,
    );
}

#[allow(clippy::too_many_arguments)]
fn emit_face_into(
    vertices: &mut Vec<TerrainVertex>,
    indices: &mut Vec<u32>,
    block_pos: [f32; 3],
    positions: &[[f32; 3]; 4],
    direction: Option<Direction>,
    uvs: &[[f32; 2]; 4],
    lights: [VertexLight; 4],
    region: AtlasRegion,
    tint: u32,
) {
    let base = vertices.len() as u32;
    let face = face_code(direction);
    for i in 0..4 {
        vertices.push(TerrainVertex {
            block: 0,
            position: [
                block_pos[0] + positions[i][0],
                block_pos[1] + positions[i][1],
                block_pos[2] + positions[i][2],
            ],
            sprite_uv: uvs[i],
            sprite: region.sprite,
            face,
            light: lights[i],
            tint,
        });
    }

    let brightness = lights.map(VertexLight::brightness);
    if brightness[0] + brightness[2] > brightness[1] + brightness[3] {
        indices.extend_from_slice(&[base + 1, base + 2, base + 3, base + 3, base, base + 1]);
    } else {
        indices.extend_from_slice(&[base, base + 1, base + 2, base + 2, base + 3, base]);
    }
}

pub fn cube_face_geometry(dir: Direction) -> ([[f32; 3]; 4], [[f32; 2]; 4]) {
    let (from, to) = ([0.0; 3], [1.0; 3]);
    (
        face_positions(dir, from, to),
        face_uvs(dir, from, to, None, None),
    )
}

#[cfg(test)]
mod linear_quad_tests {
    use super::{TerrainVertex, linear_quads};
    use crate::chunk::block_lighter::{LightLevels, VertexLight};
    use crate::chunk::quad_indices;

    fn vertex(n: u32) -> TerrainVertex {
        TerrainVertex {
            position: [n as f32, 0.0, 0.0],
            sprite_uv: [0.0; 2],
            sprite: 0,
            face: 0,
            light: VertexLight::flat(1.0, LightLevels::new(15, 0)),
            tint: 0,
            block: 0,
        }
    }

    /// The triangles `indices` draw, as their corners' positions.
    fn triangles(vertices: &[TerrainVertex], indices: &[u32]) -> Vec<[f32; 3]> {
        indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.map(|i| vertices[i as usize].position[0]))
            .collect()
    }

    #[test]
    fn the_shared_pattern_draws_the_same_triangles_flipped_or_not() {
        let vertices: Vec<_> = (0..12).map(vertex).collect();
        // Plain, flipped (the mesher's AO diagonal), then plain in another
        // layer.
        let solid = [0, 1, 2, 2, 3, 0, 5, 6, 7, 7, 4, 5];
        let translucent = [8, 9, 10, 10, 11, 8];
        let linear = linear_quads(&vertices, [&solid, &[], &translucent]);
        let pattern = quad_indices::pattern(3);
        let before: Vec<_> = [&solid[..], &translucent[..]]
            .iter()
            .flat_map(|indices| triangles(&vertices, indices))
            .collect();
        assert_eq!(triangles(&linear, &pattern), before);
    }
}

#[cfg(test)]
mod face_tests {
    use eternal_world::block::BlockStateTable;
    use eternal_world::block::direction::Direction;

    use super::should_render_face;

    #[test]
    fn faces_hide_as_vanilla_should_render_face_decides() {
        let table = BlockStateTable::native();
        let state =
            |name, props: &[(&str, &str)]| table.block_state_data(table.find_state(name, props));
        let stone = state("stone", &[]);
        let ice = state("ice", &[]);
        let glass = state("glass", &[]);
        let one_layer = state("snow", &[("layers", "1")]);
        let three_layers = state("snow", &[("layers", "3")]);
        let bottom_slab = state("oak_slab", &[("type", "bottom"), ("waterlogged", "false")]);
        let fence = state("oak_fence", &[("waterlogged", "false")]);
        let air = state("air", &[]);

        // A full occluding neighbour hides the face; air and glass don't.
        assert!(!should_render_face(stone, stone, Direction::North));
        assert!(should_render_face(stone, air, Direction::North));
        assert!(should_render_face(stone, glass, Direction::North));
        // Half-transparent blocks skip their own kind only.
        assert!(!should_render_face(ice, ice, Direction::North));
        assert!(should_render_face(ice, glass, Direction::North));
        assert!(should_render_face(glass, ice, Direction::North));
        // Partial shapes compare their face masks: equal snow layers hide
        // each other's sides, a taller one shows above a shorter one, and
        // a slab's full bottom hides the block below's top.
        assert!(!should_render_face(one_layer, one_layer, Direction::East));
        assert!(!should_render_face(
            one_layer,
            three_layers,
            Direction::East
        ));
        assert!(should_render_face(three_layers, one_layer, Direction::East));
        assert!(should_render_face(one_layer, air, Direction::Up));
        assert!(!should_render_face(stone, bottom_slab, Direction::Up));
        assert!(should_render_face(stone, bottom_slab, Direction::North));
        // No masks for a fence post: its neighbours' faces stay.
        assert!(should_render_face(stone, fence, Direction::North));
    }
}

#[cfg(test)]
mod fluid_height_tests {
    use eternal_world::block::BlockStateTable;
    use eternal_world::block::direction::Direction;

    use super::{
        average_fluid_corner_height, fluid_face_occluded_by_self, fluid_face_occluded_by_state,
    };

    #[test]
    fn fluid_corner_averaging_matches_vanilla_weighting() {
        let unsampled = || unreachable!("corner sampled without a fluid side");
        let low = 1.0_f32 / 9.0;
        let source = 8.0_f32 / 9.0;
        let isolated = average_fluid_corner_height(low, 0.0, 0.0, unsampled);
        assert!((isolated - low / 3.0).abs() < 1e-7);
        let flat = average_fluid_corner_height(low, low, low, || low);
        assert!((flat - low).abs() < 1e-7);
        let weighted = average_fluid_corner_height(source, source, source, || source);
        assert!((weighted - source).abs() < 1e-7);

        assert_eq!(average_fluid_corner_height(low, 1.0, 0.0, unsampled), 1.0);
        assert_eq!(average_fluid_corner_height(low, low, low, || 1.0), 1.0);
    }

    /// `FluidRenderer` puts `u0` at each side's `x0`/`z0` corner: west on
    /// the north face, east on the south, south on the west and north on
    /// the east.
    #[test]
    fn fluid_sides_start_their_texture_at_vanilla_corner() {
        use eternal_bake::model::{Direction, face_positions};
        let uvs = super::fluid_side_uvs(0.75, 0.5);
        for (dir, axis, u0_at) in [
            (Direction::North, 0, 0.0),
            (Direction::South, 0, 1.0),
            (Direction::West, 2, 1.0),
            (Direction::East, 2, 0.0),
        ] {
            let positions = face_positions(dir, [0.0; 3], [1.0; 3]);
            for (position, uv) in positions.iter().zip(uvs) {
                assert_eq!(uv[0] == 0.0, position[axis] == u0_at, "{dir:?}");
            }
        }
        assert_eq!(uvs[0][1], 0.125);
        assert_eq!(uvs[3][1], 0.25);
    }

    #[test]
    fn flowing_top_uvs_turn_with_the_flow() {
        // Flowing south (+z) is a heading of zero after the quarter turn.
        let south = super::flowing_top_uvs(glam::dvec3(0.0, 0.0, 1.0));
        let expected = [[0.25, 0.25], [0.25, 0.75], [0.75, 0.75], [0.75, 0.25]];
        for (got, want) in south.iter().zip(expected) {
            assert!((got[0] - want[0]).abs() < 1e-6 && (got[1] - want[1]).abs() < 1e-6);
        }
        // Flowing east turns it a quarter: the corners rotate one place.
        let east = super::flowing_top_uvs(glam::dvec3(1.0, 0.0, 0.0));
        assert!((east[0][0] - 0.75).abs() < 1e-6 && (east[0][1] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn fluid_face_occlusion_matches_vanilla_height_aware_slab_rules() {
        let block_state_table = BlockStateTable::native();
        let stone = block_state_table.find_state("stone", &[]);
        let bottom = block_state_table
            .find_state("oak_slab", &[("type", "bottom"), ("waterlogged", "false")]);
        let top =
            block_state_table.find_state("oak_slab", &[("type", "top"), ("waterlogged", "false")]);
        let occluded = |state, direction, height| {
            fluid_face_occluded_by_state(
                block_state_table.block_state_data(state),
                direction,
                height,
            )
        };

        // Full blocks hide side faces at any height; a bottom slab only the
        // lower half.
        assert!(occluded(stone, Direction::North, 1.0 / 9.0));
        assert!(occluded(bottom, Direction::North, 0.5));
        assert!(!occluded(bottom, Direction::North, 0.75));
        assert!(!occluded(top, Direction::North, 0.5));

        // The surface is only hidden once the fluid reaches y=1.
        assert!(!occluded(stone, Direction::Up, 8.0 / 9.0));
        assert!(occluded(stone, Direction::Up, 1.0));

        // The bottom face tests the below neighbor's top face.
        assert!(occluded(top, Direction::Down, 8.0 / 9.0));
        assert!(!occluded(bottom, Direction::Down, 8.0 / 9.0));
    }

    #[test]
    fn partial_occluders_without_face_masks_keep_fluid_faces() {
        let block_state_table = BlockStateTable::native();
        for name in ["oak_fence", "cobblestone_wall", "chest"] {
            let state = block_state_table.find_state(name, &[("waterlogged", "true")]);
            for dir in [Direction::North, Direction::South, Direction::Down] {
                assert!(
                    !fluid_face_occluded_by_self(block_state_table.block_state_data(state), dir),
                    "{name} hides its own {dir:?} water face"
                );
                assert!(
                    !fluid_face_occluded_by_state(
                        block_state_table.block_state_data(state),
                        dir,
                        8.0 / 9.0
                    ),
                    "{name} hides a neighbor's {dir:?} water face"
                );
            }
        }
    }
}

#[cfg(test)]
mod layer_tests {
    use super::{AtlasRegion, LightLevels, MeshSink, VertexLight, emit_face};

    #[test]
    fn a_face_goes_to_the_layer_its_sprites_transparency_picks() {
        let layer = |opaque, translucent| {
            let mut sink = MeshSink::default();
            let region = AtlasRegion {
                opaque,
                translucent,
                ..AtlasRegion::UNIT
            };
            let light = [VertexLight::flat(1.0, LightLevels::new(15, 0)); 4];
            emit_face(
                &mut sink,
                [0.0; 3],
                &[[0.0; 3]; 4],
                None,
                &[[0.0; 2]; 4],
                light,
                region,
                0,
            );
            [sink.solid.len(), sink.cutout.len(), sink.translucent.len()]
        };
        assert_eq!(layer(true, false), [6, 0, 0]);
        assert_eq!(layer(false, false), [0, 6, 0]);
        assert_eq!(layer(false, true), [0, 0, 6]);
    }
}

#[cfg(test)]
mod terrain_uv_tests {
    use super::{
        LightLevels, MAX_BLOCK_STATES, PackedVertex, TERRAIN_UV_FIXED_SCALE, TerrainVertex,
        VertexLight, pack_vertex,
    };

    fn packed(sprite_uv: [f32; 2]) -> PackedVertex {
        pack_vertex(&TerrainVertex {
            block: 0,
            position: [0.0; 3],
            sprite_uv,
            sprite: 0,
            face: 0,
            light: VertexLight::flat(1.0, LightLevels::new(0, 0)),
            tint: 0,
        })
    }

    /// The shader's `unpack_sprite_uv`.
    fn decoded(sprite_uv: [f32; 2]) -> [f32; 2] {
        packed(sprite_uv)
            .sprite_uv_fixed()
            .map(|x| f32::from(x) / TERRAIN_UV_FIXED_SCALE)
    }

    /// Eternal: a quad record decodes to exactly the vertices it packed,
    /// corner by corner, with what differs per corner kept per corner.
    #[test]
    fn a_quad_record_decodes_to_its_vertices() {
        let corner = |k: u8| TerrainVertex {
            block: 3071,
            position: [0.25 * f32::from(k), 1.0 - 0.125 * f32::from(k), 0.5],
            sprite_uv: [f32::from(k) / 3.0, 1.0 - f32::from(k) / 3.0],
            sprite: 1234,
            face: 5,
            light: VertexLight {
                ao: 0.2 * f32::from(k + 1),
                ..VertexLight::flat(0.6, LightLevels::new(k * 4, 15 - k * 3))
            },
            tint: super::pack_tint_shifted([0.9, 0.4, 0.1]),
        };
        let vertices: Vec<TerrainVertex> = (0..4).chain(0..4).map(corner).collect();
        let packed = super::TerrainVertices::pack(&vertices);
        assert_eq!(packed.len(), 8);
        assert_eq!(packed.bytes().len(), 2 * 56);
        let want: Vec<PackedVertex> = vertices.iter().map(pack_vertex).collect();
        assert_eq!(packed.vertices(), want);
    }

    #[test]
    fn sprite_edges_round_trip_exactly() {
        for uv in [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]] {
            assert_eq!(decoded(uv), uv);
        }
    }

    #[test]
    fn fractions_keep_their_precision() {
        const HALF_STEP: f32 = 0.5 / TERRAIN_UV_FIXED_SCALE + f32::EPSILON;
        for uv in [[0.25_f32, 0.75], [0.5, 0.0625], [0.3, 0.9]] {
            let [u, v] = decoded(uv);
            assert!((u - uv[0]).abs() <= HALF_STEP, "{uv:?} -> {u}");
            assert!((v - uv[1]).abs() <= HALF_STEP, "{uv:?} -> {v}");
        }
    }

    #[test]
    fn uvs_outside_one_sprite_clamp() {
        assert_eq!(decoded([-0.5, 1.5]), [0.0, 1.0]);
    }

    #[test]
    fn u_packs_low_v_above_and_sky_light_on_top() {
        assert_eq!(size_of::<PackedVertex>(), 20);
        assert_eq!(packed([1.0, 0.0]).uv, 0x0000_0FFF);
        assert_eq!(packed([0.0, 1.0]).uv, 0x00FF_F000);
        assert_eq!(packed([1.0, 1.0]).uv >> 24, 0);
    }

    #[test]
    fn light_packs_block_and_sky_with_the_tint_unshaded() {
        let vertex = pack_vertex(&TerrainVertex {
            block: 0,
            position: [0.0; 3],
            sprite_uv: [0.0; 2],
            sprite: 0,
            face: 0,
            light: VertexLight::flat(0.5, LightLevels::new(15, 7)),
            tint: super::pack_tint_shifted([1.0, 0.5, 0.0]),
        });
        assert_eq!(vertex.uv >> 24, 240);
        assert_eq!(vertex.light_tint, [112, 255, 128, 0]);
        assert_eq!(vertex.shade, [255, 128]);
    }

    #[test]
    fn shades_stay_apart_and_the_block_is_kept() {
        let vertex = pack_vertex(&TerrainVertex {
            block: 35_000,
            position: [0.0; 3],
            sprite_uv: [0.0; 2],
            sprite: 0,
            face: 0,
            light: VertexLight {
                ao: 0.2,
                ..VertexLight::flat(0.6, LightLevels::new(15, 7))
            },
            tint: super::pack_tint_shifted([1.0, 0.5, 0.0]),
        });
        assert_eq!(vertex.light_tint, [112, 255, 128, 0]);
        assert_eq!(vertex.shade, [51, 153]);
        assert_eq!(vertex.block, 35_000);
    }

    #[test]
    fn every_block_state_fits_the_vertex() {
        let table = eternal_world::block::BlockStateTable::native();
        assert!(
            table.state_count() <= MAX_BLOCK_STATES,
            "{}",
            table.state_count()
        );
    }
}

#[cfg(test)]
mod tint_tests {
    use eternal_bake::render_assets::Tint;
    use eternal_world::block::BlockStateTable;

    use super::{blend_color_with_radius, tint_sample_y};

    #[test]
    fn biome_blend_matches_vanilla_integer_channel_division() {
        let color = blend_color_with_radius(0, 0, 1, |x, z| {
            let red = if x == 0 && z == 0 { 16 } else { 17 };
            [red as f32 / 255.0, 0.0, 0.0]
        });
        assert_eq!(color, [16.0 / 255.0, 0.0, 0.0]);
    }

    #[test]
    fn double_grass_upper_half_samples_the_lower_block_y() {
        let block_state_table = BlockStateTable::native();
        let lower = block_state_table.find_state("tall_grass", &[("half", "lower")]);
        let upper = block_state_table.find_state("tall_grass", &[("half", "upper")]);
        assert_eq!(
            tint_sample_y(Tint::DoubleGrass, lower, 64, block_state_table),
            64
        );
        assert_eq!(
            tint_sample_y(Tint::DoubleGrass, upper, 64, block_state_table),
            63
        );
        assert_eq!(tint_sample_y(Tint::Grass, upper, 64, block_state_table), 64);
    }
}

#[cfg(test)]
mod poll_order_tests {
    use super::poll_order;

    #[test]
    fn closer_recompiles_go_first_at_most_twice_in_a_row() {
        let recompiles = vec![(1.0, "r1"), (2.0, "r2"), (3.0, "r3")];
        let initial = vec![(5.0, "i5"), (9.0, "i9")];
        assert_eq!(
            poll_order(recompiles, initial),
            ["r1", "r2", "i5", "r3", "i9"]
        );
    }

    #[test]
    fn a_farther_recompile_waits_for_closer_initial_compiles() {
        let recompiles = vec![(5.0, "r5")];
        let initial = vec![(2.0, "i2"), (1.0, "i1")];
        assert_eq!(poll_order(recompiles, initial), ["i1", "i2", "r5"]);
    }
}

#[cfg(test)]
mod to_u8_tests {
    use super::to_u8;

    #[test]
    fn rounds_as_round_does() {
        let reference = |f: f32| (f * 255.0).round() as u8;
        let near = |f: f32| {
            [
                f32::from_bits(f.to_bits() - 1),
                f,
                f32::from_bits(f.to_bits() + 1),
            ]
        };
        // Every channel value and every half step between them, each with its
        // neighbouring floats.
        for half_steps in 1..=520 {
            for f in near(half_steps as f32 / 510.0) {
                assert_eq!(to_u8(f), reference(f), "{f}");
                assert_eq!(to_u8(-f), reference(-f), "-{f}");
            }
        }
        for f in [
            0.0,
            -0.0,
            1.0e9,
            -1.0e9,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ] {
            assert_eq!(to_u8(f), reference(f), "{f}");
        }
    }
}
