//! Entity shadows: vanilla `EntityRenderer.extractShadow` and
//! `ShadowFeatureRenderer` (26.2), one quad per lit, full block under an
//! entity.

use eternal_game::world::block::{BlockStateData, BlockStateTable};
use eternal_game::world::chunk::{Chunk, ChunkLightData, ChunkStore};
use eternal_resources::{ResourceManager, resource_id};
use eternal_world::block::entity_kinds::is_invisible_block;
use eternal_world::block_shape::{LocalBox, is_collision_shape_full_block, outline_shape};
use eternal_world::light::lightmap_brightness;
use eternal_world::position::ChunkPos;
use glam::{DVec3, Vec3};
use pomme_block::BlockState;

use crate::renderer::camera::CameraUniform;
use crate::renderer::{rhi, shader, util};

/// Something that casts a shadow, with vanilla's `getShadowRadius` and
/// `getShadowStrength`; radius 0 casts none.
#[derive(Clone, Copy, Default)]
pub struct ShadowCaster {
    pub position: DVec3,
    /// Vanilla's render offset (a pufferfish's bob, an enderman's shake): it
    /// moves the quads, not which blocks they land on.
    pub offset: DVec3,
    pub radius: f32,
    pub strength: f32,
}

/// What a frame's shadows read: who casts them, onto which blocks, and the
/// light those blocks are in.
#[derive(Clone, Copy)]
pub struct ShadowScene<'a> {
    pub casters: &'a [ShadowCaster],
    pub chunks: &'a ChunkStore,
    pub block_state_table: BlockStateTable,
    pub sky_darken: u8,
    pub ambient_light: f32,
}

/// Per-vertex data for shadow quads.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ShadowVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
    pub uv: [f32; 2],
}

/// Eternal: a shadow piece's four corners, drawn indexed as two triangles
/// (a third fewer vertex bytes written each frame than six vertices).
const VERTS_PER_QUAD: usize = 4;
const MAX_SHADOW_QUADS: usize = 2730;
const MAX_SHADOW_VERTS: usize = MAX_SHADOW_QUADS * VERTS_PER_QUAD;
/// Vanilla `EntityRenderer.MAX_SHADOW_RADIUS`.
const MAX_SHADOW_RADIUS: f32 = 32.0;

pub struct EntityShadowPipeline {
    pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    texture_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    texture_set: rhi::backend::BindGroup,
    camera_buffers: Vec<rhi::backend::Buffer>,
    vertex_buffers: Vec<rhi::backend::Buffer>,
    /// Eternal: [`quad_indices`] for the most quads, never rewritten, so
    /// every frame in flight shares it.
    index_buffer: rhi::backend::Buffer,
    texture: rhi::backend::Texture,
    texture_sampler: rhi::backend::Sampler,
    /// This frame's vertices, kept between frames for its capacity.
    verts: Vec<ShadowVertex>,
}

impl EntityShadowPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let texture_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout =
            rhi::backend::create_pipeline_layout(device, &[camera_layout, texture_layout], None);

        let pipeline = create_pipeline(device, targets, pipeline_layout);

        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            size_of::<CameraUniform>() as u64,
            "entity_shadow_camera",
        );

        let texture = load_shadow_texture(device, resources);

        let texture_sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR);

        let texture_set =
            util::create_texture_group(device, texture_layout, texture.handle(), texture_sampler);

        let vertex_buffers = (0..crate::renderer::MAX_FRAMES_IN_FLIGHT)
            .map(|_| {
                rhi::backend::Buffer::new(
                    device,
                    "entity_shadow_vertices",
                    (MAX_SHADOW_VERTS * size_of::<ShadowVertex>()) as u64,
                    rhi::BufferUsages::VERTEX,
                    super::entity_renderer::stream_location(),
                )
            })
            .collect();
        let index_buffer = rhi::backend::Buffer::with_data(
            device,
            "entity_shadow_indices",
            bytemuck::cast_slice(&quad_indices(MAX_SHADOW_QUADS)),
            rhi::BufferUsages::INDEX,
        );

        Self {
            pipeline,
            pipeline_layout,
            camera_layout,
            texture_layout,
            camera_sets,
            texture_set,
            camera_buffers,
            vertex_buffers,
            index_buffer,
            texture,
            texture_sampler,
            verts: Vec::with_capacity(MAX_SHADOW_VERTS),
        }
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.pipeline.destroy(device);
        self.pipeline = create_pipeline(device, targets, self.pipeline_layout);
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        let bytes = bytemuck::bytes_of(uniform);
        self.camera_buffers[frame].write(bytes);
    }

    pub fn draw(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        scene: &ShadowScene,
        anchor: DVec3,
        camera_pos: DVec3,
    ) {
        self.verts.clear();
        for caster in scene.casters {
            if !extract_shadow(&mut self.verts, scene, caster, anchor, camera_pos) {
                break;
            }
        }
        if self.verts.is_empty() {
            return;
        }

        let bytes = bytemuck::cast_slice::<ShadowVertex, u8>(&self.verts);
        self.vertex_buffers[frame].write(bytes);

        pass.set_pipeline(&self.pipeline);
        pass.set_bind_groups(0, &[self.camera_sets[frame], self.texture_set]);
        pass.set_vertex_buffer(0, self.vertex_buffers[frame].handle());
        pass.set_index_buffer(self.index_buffer.handle());
        let quads = self.verts.len() / VERTS_PER_QUAD;
        pass.draw_indexed((quads * 6) as u32, 1, 0, 0, 0);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.camera_buffers);
        util::destroy_buffers(device, &mut self.vertex_buffers);
        std::mem::take(&mut self.index_buffer).destroy(device);
        std::mem::take(&mut self.texture).destroy(device);

        self.texture_sampler.destroy(device);
        self.pipeline.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.texture_set.destroy(device);
        self.camera_layout.destroy(device);
        self.texture_layout.destroy(device);
    }
}

/// Vanilla `extractShadow`, appending one quad per `extractShadowPiece`;
/// `false` once the buffer is full.
fn extract_shadow(
    verts: &mut Vec<ShadowVertex>,
    scene: &ShadowScene,
    caster: &ShadowCaster,
    anchor: DVec3,
    camera_pos: DVec3,
) -> bool {
    let radius = caster.radius.min(MAX_SHADOW_RADIUS);
    if radius <= 0.0 {
        return true;
    }
    let pos = caster.position;
    let pow =
        ((1.0 - pos.distance_squared(camera_pos) / 256.0) * f64::from(caster.strength)) as f32;
    if pow <= 0.0 {
        return true;
    }
    let r = f64::from(radius);
    let depth = (pow / 0.5 - 1.0).min(radius);
    let y0 = floor_i32(pos.y - f64::from(depth));
    let y1 = floor_i32(pos.y);
    let (x0, x1) = (floor_i32(pos.x - r), floor_i32(pos.x + r));
    let (z0, z1) = (floor_i32(pos.z - r), floor_i32(pos.z + r));
    let origin = (pos + caster.offset - anchor).as_vec3();
    // Eternal: a shadow's cells nearly always lie in one chunk column, so it
    // locks that column and finds its light once, not per cell (vanilla
    // reads the level per block).
    let single = x0 >> 4 == x1 >> 4 && z0 >> 4 == z1 >> 4;
    let shared_lock = if single {
        scene
            .chunks
            .borrow_chunk(&ChunkPos::new(x0 >> 4, z0 >> 4))
            .map(|lock| lock.read())
    } else {
        None
    };
    let shared = single.then(|| Column {
        chunk: shared_lock.as_deref(),
        light: column_light(scene.chunks, x0 >> 4, z0 >> 4),
        min_y: scene.chunks.min_y(),
    });
    for z in z0..=z1 {
        for x in x0..=x1 {
            let full = if let Some(column) = shared {
                !column_pieces(verts, scene, column, pos, pow, origin, radius, x, z, y0, y1)
            } else {
                let lock = scene
                    .chunks
                    .borrow_chunk(&ChunkPos::new(x >> 4, z >> 4))
                    .map(|lock| lock.read());
                let column = Column {
                    chunk: lock.as_deref(),
                    light: column_light(scene.chunks, x >> 4, z >> 4),
                    min_y: scene.chunks.min_y(),
                };
                !column_pieces(verts, scene, column, pos, pow, origin, radius, x, z, y0, y1)
            };
            if full {
                return false;
            }
        }
    }
    true
}

/// The pieces of the cells `y0..=y1` over block column (`x`, `z`);
/// `false` once the buffer is full.
fn column_pieces(
    verts: &mut Vec<ShadowVertex>,
    scene: &ShadowScene,
    column: Column,
    pos: DVec3,
    pow: f32,
    origin: Vec3,
    radius: f32,
    x: i32,
    z: i32,
    y0: i32,
    y1: i32,
) -> bool {
    for y in y0..=y1 {
        let Some((shape, alpha)) = shadow_piece(scene, column, pos, pow, x, y, z) else {
            continue;
        };
        if verts.len() + VERTS_PER_QUAD > MAX_SHADOW_VERTS {
            return false;
        }
        let rel = Vec3::new(
            (f64::from(x) - pos.x) as f32,
            (f64::from(y) - pos.y) as f32,
            (f64::from(z) - pos.z) as f32,
        );
        push_quad(verts, origin, rel, shape, radius, alpha);
    }
    true
}

/// Eternal: one chunk column's blocks and light, looked up once for a
/// shadow's cells in it. Reads give what [`ChunkStore::get_block_state`]
/// and [`ChunkStore::max_local_raw_brightness`] give for the same cell.
#[derive(Clone, Copy)]
struct Column<'a> {
    chunk: Option<&'a Chunk>,
    light: Option<&'a ChunkLightData>,
    min_y: i32,
}

impl Column<'_> {
    /// Missing columns read as air, as in `ChunkStore::get_block_state`.
    fn block_state(self, x: i32, y: i32, z: i32) -> BlockState {
        self.chunk.map_or(BlockState::AIR, |chunk| {
            chunk.block_state(x, y, z, self.min_y)
        })
    }

    /// Vanilla `getMaxLocalRawBrightness`; a column without light data reads
    /// as open sky and no block light, as in `ChunkStore`.
    fn max_local_raw_brightness(self, x: i32, y: i32, z: i32, sky_darken: u8) -> u8 {
        let Some(light) = self.light else {
            return 15u8.saturating_sub(sky_darken);
        };
        let (lx, lz) = (x.rem_euclid(16), z.rem_euclid(16));
        light
            .get_block_light(lx, y, lz)
            .max(light.get_sky_light(lx, y, lz).saturating_sub(sky_darken))
    }
}

fn column_light(chunks: &ChunkStore, cx: i32, cz: i32) -> Option<&ChunkLightData> {
    chunks.light_data.get(&(cx, cz)).map(|light| &**light)
}

/// Eternal: `v.floor() as i32`, exact for every `f64` (saturating, NaN to
/// 0), without the libm `floor` call the x86-64 baseline makes of it.
fn floor_i32(v: f64) -> i32 {
    let t = v as i32;
    if f64::from(t) > v {
        t.saturating_sub(1)
    } else {
        t
    }
}

/// Vanilla `extractShadowPiece` for the cell at (x, y, z): the bounds of the
/// block below and the piece's alpha, or `None` where no shadow lands.
fn shadow_piece(
    scene: &ShadowScene,
    column: Column,
    pos: DVec3,
    pow: f32,
    x: i32,
    y: i32,
    z: i32,
) -> Option<(LocalBox, f32)> {
    let power_at_depth = pow - (pos.y - f64::from(y)) as f32 * 0.5;
    let below = scene
        .block_state_table
        .block_state_data(column.block_state(x, y - 1, z));
    if !takes_a_shadow(below) {
        return None;
    }
    let brightness = column.max_local_raw_brightness(x, y, z, scene.sky_darken);
    if brightness <= 3 {
        return None;
    }
    let shape = bounds(outline_shape(below))?;
    let alpha = (power_at_depth * 0.5 * lightmap_brightness(brightness, scene.ambient_light))
        .clamp(0.0, 1.0);
    Some((shape, alpha))
}

/// Whether a shadow can lie on `state`: it renders, and fills its cell.
/// Eternal: the shape test first, which turns air away without the name
/// compares.
fn takes_a_shadow(block_state_data: &BlockStateData) -> bool {
    is_collision_shape_full_block(block_state_data) && !is_invisible_block(block_state_data.id())
}

/// Vanilla `ShadowFeatureRenderer`: the piece's quad, `rel` from the caster
/// to the cell and `origin` from the anchor to the caster. Eternal: four
/// corners, drawn as triangles (c0, c1, c2) and (c0, c2, c3) through
/// [`quad_indices`].
fn push_quad(
    verts: &mut Vec<ShadowVertex>,
    origin: Vec3,
    rel: Vec3,
    shape: LocalBox,
    radius: f32,
    alpha: f32,
) {
    let x0 = rel.x + shape[0] as f32;
    let x1 = rel.x + shape[3] as f32;
    let y = rel.y + shape[1] as f32;
    let z0 = rel.z + shape[2] as f32;
    let z1 = rel.z + shape[5] as f32;
    let uv = |p: f32| -p / (2.0 * radius) + 0.5;
    let corner = |x: f32, z: f32| ShadowVertex {
        position: (origin + Vec3::new(x, y, z)).to_array(),
        color: [1.0, 1.0, 1.0, alpha],
        uv: [uv(x), uv(z)],
    };
    verts.extend_from_slice(&[
        corner(x0, z0),
        corner(x0, z1),
        corner(x1, z1),
        corner(x1, z0),
    ]);
}

/// Eternal: each quad's two triangles over its four corners, the order the
/// six vertices per quad were once written in.
fn quad_indices(quads: usize) -> Vec<u32> {
    (0..quads as u32)
        .flat_map(|quad| [0, 1, 2, 0, 2, 3].map(|corner| quad * 4 + corner))
        .collect()
}

/// Vanilla `VoxelShape.bounds`: the box around every part of the shape.
fn bounds(boxes: &[LocalBox]) -> Option<LocalBox> {
    let (&first, rest) = boxes.split_first()?;
    Some(rest.iter().fold(first, |mut b, part| {
        for i in 0..3 {
            b[i] = b[i].min(part[i]);
            b[i + 3] = b[i + 3].max(part[i + 3]);
        }
        b
    }))
}

fn load_shadow_texture(
    device: &rhi::backend::Device,
    resources: &dyn ResourceManager,
) -> rhi::backend::Texture {
    let key = resource_id!("minecraft:textures/misc/shadow.png");
    let (pixels, w, h) = if let Some((p, width, height)) = util::load_asset_png(resources, &key) {
        (p, width, height)
    } else {
        tracing::warn!("Failed to load shadow texture from {}, using fallback", key);
        // 64x64 fallback circular gradient
        let mut p = Vec::with_capacity(64 * 64 * 4);
        for y in 0..64 {
            for x in 0..64 {
                let dx = (x as f32 - 31.5) / 32.0;
                let dy = (y as f32 - 31.5) / 32.0;
                let dist = (dx * dx + dy * dy).sqrt();
                let a = ((1.0 - dist).clamp(0.0, 1.0) * 255.0) as u8;
                p.extend_from_slice(&[0, 0, 0, a]);
            }
        }
        (p, 64, 64)
    };

    util::create_sampled_texture(device, "entity_shadow_texture", &pixels, w, h)
}

fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            depth: Some(rhi::DepthState::READ_ONLY),
            blend: Some(rhi::BlendState::OVER_REPLACE_ALPHA),
            ..rhi::RenderPipelineDesc::new(
                "entity shadow",
                shader::include_shader!("entity_shadow.vert"),
                shader::include_shader!("entity_shadow.frag"),
                &[rhi::vertex_buffer!(
                    ShadowVertex,
                    [Float32x3, Float32x4, Float32x2]
                )],
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadows_land_only_on_full_visible_blocks() {
        let blocks = BlockStateTable::native();
        for (name, props, expected) in [
            ("stone", &[][..], true),
            ("grass_block", &[("snowy", "false")][..], true),
            (
                "stone_slab",
                &[("type", "bottom"), ("waterlogged", "false")][..],
                false,
            ),
            (
                "stone_slab",
                &[("type", "double"), ("waterlogged", "false")][..],
                true,
            ),
            ("short_grass", &[][..], false),
            ("barrier", &[("waterlogged", "false")][..], false),
            ("water", &[("level", "0")][..], false),
        ] {
            assert_eq!(
                takes_a_shadow(blocks.block_state_data(blocks.find_state(name, props))),
                expected,
                "{name} {props:?}"
            );
        }
    }

    #[test]
    fn bounds_wrap_every_part() {
        let boxes = [
            [0.0, 0.0, 0.0, 1.0, 0.5, 1.0],
            [0.25, 0.5, 0.25, 0.75, 1.0, 0.75],
        ];
        assert_eq!(bounds(&boxes), Some([0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        assert_eq!(bounds(&[]), None);
    }

    #[test]
    fn floor_i32_is_floor_as_i32() {
        let edge = [
            0.0,
            -0.0,
            0.5,
            -0.5,
            1.0,
            -1.0,
            -1.0 - f64::EPSILON,
            0.999_999_999_999,
            -0.000_000_000_001,
            1e-300,
            -1e-300,
            123.75,
            -123.25,
            2_147_483_646.5,
            2_147_483_647.0,
            2_147_483_647.9,
            2_147_483_648.0,
            -2_147_483_647.5,
            -2_147_483_648.0,
            -2_147_483_648.5,
            -2_147_483_649.0,
            1e20,
            -1e20,
            f64::MAX,
            f64::MIN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ];
        // And a sweep through block coordinates around zero and far out.
        let sweep = (-4000..4000).flat_map(|i| {
            let v = f64::from(i) * 0.137;
            [v, v + 30_000_000.0, v - 30_000_000.0]
        });
        for v in edge.into_iter().chain(sweep) {
            assert_eq!(floor_i32(v), v.floor() as i32, "{v}");
        }
    }

    #[test]
    fn quads_index_their_corners_as_two_triangles() {
        assert_eq!(quad_indices(2), [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
    }

    /// A column's reads match the store's own for every cell, in loaded and
    /// missing columns, at several sky darkenings.
    #[test]
    fn column_reads_match_the_store() {
        use std::sync::Arc;

        use eternal_world::light::DataLayer;

        let blocks = BlockStateTable::native();
        let store = {
            let mut store = ChunkStore::new(2);
            let sections = store.section_count() as usize;
            store.insert_chunk(ChunkPos::new(0, 0), Chunk::empty(sections));
            let mut sky = DataLayer::filled(15);
            let mut block = DataLayer::new();
            for (x, z, level) in [(1, 1, 0), (2, 3, 7), (5, 5, 12), (15, 0, 2)] {
                sky.set(x, 0, z, level);
                block.set(x, 0, z, 14 - level);
            }
            let layers = sections + 2;
            let mut sky_sections = vec![None; layers];
            let mut block_sections = vec![None; layers];
            // World y 64 to 79 in a -64..320 world.
            sky_sections[9] = Some(sky);
            block_sections[9] = Some(block);
            store.light_data.insert(
                (0, 0),
                Arc::new(ChunkLightData {
                    sky_sections,
                    block_sections,
                    min_y: store.min_y(),
                    has_sky: true,
                    sky_top_section: Some(10),
                }),
            );
            let stone = blocks.find_state("stone", &[]);
            for (x, y, z) in [(1, 63, 1), (2, 64, 3), (5, 70, 5), (15, 63, 0)] {
                store.set_block_state(x, y, z, stone, blocks);
            }
            store
        };
        for z in -3..19 {
            for x in -3..19 {
                let lock = store
                    .borrow_chunk(&ChunkPos::new(x >> 4, z >> 4))
                    .map(|lock| lock.read());
                let column = Column {
                    chunk: lock.as_deref(),
                    light: column_light(&store, x >> 4, z >> 4),
                    min_y: store.min_y(),
                };
                for y in 40..90 {
                    assert_eq!(
                        column.block_state(x, y, z),
                        store.get_block_state(x, y, z),
                        "{x} {y} {z}"
                    );
                    for darken in [0, 4, 11, 15] {
                        assert_eq!(
                            column.max_local_raw_brightness(x, y, z, darken),
                            store.max_local_raw_brightness(x, y, z, darken),
                            "{x} {y} {z} {darken}"
                        );
                    }
                }
            }
        }
    }
}
