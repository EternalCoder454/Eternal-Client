use std::f32::consts::{FRAC_PI_2, PI};

use eternal_game::world::block::model::{BakedQuad, Direction, direction_from_positions};
use eternal_game::world::block::render_assets::{BlockRenderView, ModelSeed};
use eternal_models::entity_model::EntityVertex;
use eternal_resources::{ResourceId, ResourceManager, resource_id};
use eternal_terrain::chunk::mesher::{CUBE_FACE_DIRS, cube_face_geometry};
use eternal_world::block::BlockStateData;
use eternal_world::position::BlockPos;
use glam::{Quat, Vec3};
use pomme_block::BlockState;

use crate::renderer::camera::CameraUniform;
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, rhi, shader, util};

const STAGE_COUNT: u32 = 10;
/// Vertex-buffer capacity (a multiple of 6). Block models stay well under this;
/// an oversized model is capped with a warning rather than truncated silently.
const MAX_OVERLAY_VERTS: usize = 1536;

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct OverlayVertex {
    position: [f32; 3],
    uv: [f32; 2],
}

/// Maps the wrapped crack UV into one stage's row of the vertical atlas.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct OverlayPush {
    v_base: f32,
    v_scale: f32,
}

pub struct BlockOverlayPipeline {
    pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    texture_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    texture_set: rhi::backend::BindGroup,
    camera_buffers: Vec<rhi::backend::Buffer>,
    vertex_buffers: Vec<rhi::backend::Buffer>,
    /// Eternal: the cracks as `EntityVertex`es, for a shader pack's
    /// `gbuffers_damagedblock` ([`Self::draw_pack`]).
    pack_vertex_buffers: Vec<rhi::backend::Buffer>,
    atlas: rhi::backend::Texture,
    atlas_sampler: rhi::backend::Sampler,
}

impl BlockOverlayPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let texture_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, texture_layout],
            Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::FRAGMENT,
                size: size_of::<OverlayPush>() as u32,
            }),
        );

        let pipeline = create_pipeline(device, targets, pipeline_layout);

        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            size_of::<CameraUniform>() as u64,
            "block_overlay_camera",
        );

        let atlas = load_destroy_atlas(device, resources);

        let atlas_sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);

        let texture_set =
            util::create_texture_group(device, texture_layout, atlas.handle(), atlas_sampler);

        let placeholder = vec![
            OverlayVertex {
                position: [0.0; 3],
                uv: [0.0; 2],
            };
            MAX_OVERLAY_VERTS
        ];
        let bytes = bytemuck::cast_slice::<OverlayVertex, u8>(&placeholder);
        let vertex_buffers = (0..MAX_FRAMES_IN_FLIGHT)
            .map(|_| {
                rhi::backend::Buffer::with_data(
                    device,
                    "block_overlay_vertices",
                    bytes,
                    rhi::BufferUsages::VERTEX,
                )
            })
            .collect();
        let pack_vertex_buffers = (0..MAX_FRAMES_IN_FLIGHT)
            .map(|_| {
                rhi::backend::Buffer::new(
                    device,
                    "block_overlay_pack_vertices",
                    (MAX_OVERLAY_VERTS * size_of::<EntityVertex>()) as u64,
                    rhi::BufferUsages::VERTEX,
                    rhi::MemoryLocation::Host,
                )
            })
            .collect();

        Self {
            pipeline,
            pack_vertex_buffers,
            pipeline_layout,
            camera_layout,
            texture_layout,
            camera_sets,
            texture_set,
            camera_buffers,
            vertex_buffers,
            atlas,
            atlas_sampler,
        }
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        let bytes = bytemuck::bytes_of(uniform);
        self.camera_buffers[frame].write(bytes);
    }

    /// Draws each block's destroy-stage overlay: the local player's and,
    /// as vanilla's `LevelRenderer` does for every `BlockDestructionProgress`,
    /// other breakers'. The blocks share one vertex write (Eternal).
    pub fn draw_all(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        registry: BlockRenderView<'_>,
        blocks: &[(BlockPos, u32, BlockState)],
        anchor: glam::DVec3,
    ) {
        let mut vertices: Vec<OverlayVertex> = Vec::new();
        let mut ranges: Vec<(u32, u32, u32)> = Vec::new();
        for (block_pos, stage, state) in blocks {
            let built = build_overlay_vertices(registry, *state, block_pos, anchor);
            if built.is_empty() || vertices.len() + built.len() > MAX_OVERLAY_VERTS {
                continue;
            }
            ranges.push((vertices.len() as u32, built.len() as u32, *stage));
            vertices.extend(built);
        }
        if vertices.is_empty() {
            return;
        }
        let bytes = bytemuck::cast_slice::<OverlayVertex, u8>(&vertices);
        self.vertex_buffers[frame].write(bytes);

        pass.set_pipeline(&self.pipeline);
        pass.set_bind_groups(0, &[self.camera_sets[frame], self.texture_set]);
        pass.set_vertex_buffer(0, self.vertex_buffers[frame].handle());
        for (first, count, stage) in ranges {
            let push = OverlayPush {
                v_base: stage as f32 / STAGE_COUNT as f32,
                v_scale: 1.0 / STAGE_COUNT as f32,
            };
            pass.set_push_constants(rhi::ShaderStages::FRAGMENT, 0, bytemuck::bytes_of(&push));
            pass.draw(count, 1, first, 0);
        }
    }

    /// Eternal: the cracks through a shader pack's `gbuffers_damagedblock`
    /// (`pipeline`, its sets bound by the caller), as Iris draws them: each
    /// face's crack UVs moved into one tile, the stage's row given by the
    /// push block's UV offset.
    pub fn draw_pack(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        pipeline: rhi::backend::RenderPipeline,
        registry: BlockRenderView<'_>,
        blocks: &[(BlockPos, u32, BlockState)],
        anchor: glam::DVec3,
    ) {
        let mut vertices: Vec<EntityVertex> = Vec::new();
        let mut ranges: Vec<(u32, u32, u32)> = Vec::new();
        for (block_pos, stage, state) in blocks {
            let built = build_overlay_vertices(registry, *state, block_pos, anchor);
            if built.is_empty() || vertices.len() + built.len() > MAX_OVERLAY_VERTS {
                continue;
            }
            ranges.push((vertices.len() as u32, built.len() as u32, *stage));
            vertices.extend(pack_overlay_vertices(&built));
        }
        if vertices.is_empty() {
            return;
        }
        self.pack_vertex_buffers[frame].write(bytemuck::cast_slice(&vertices));
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(3, self.texture_set);
        pass.set_vertex_buffer(0, self.pack_vertex_buffers[frame].handle());
        // Full light: the cracks take the colour under them (the multiply).
        let light = crate::renderer::LightLevels::new(15, 15).lane();
        for (first, count, stage) in ranges {
            let uv = [0.0f32, stage as f32 / STAGE_COUNT as f32, 0.1, light];
            let mut bytes = [0u8; 112];
            bytes[..64]
                .copy_from_slice(bytemuck::cast_slice(&glam::Mat4::IDENTITY.to_cols_array()));
            bytes[64..80].copy_from_slice(bytemuck::cast_slice(&[1.0f32; 4]));
            bytes[80..96].copy_from_slice(bytemuck::cast_slice(&[0.0f32, 0.0, 0.0, 1.0]));
            bytes[96..112].copy_from_slice(bytemuck::cast_slice(&uv));
            pass.set_push_constants(rhi::ShaderStages::VERTEX, 0, &bytes);
            pass.draw(count, 1, first, 0);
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

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.camera_buffers);
        util::destroy_buffers(device, &mut self.vertex_buffers);
        util::destroy_buffers(device, &mut self.pack_vertex_buffers);

        self.atlas_sampler.destroy(device);
        std::mem::take(&mut self.atlas).destroy(device);

        self.pipeline.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.texture_set.destroy(device);
        self.camera_layout.destroy(device);
        self.texture_layout.destroy(device);
    }
}

/// Anchor-relative (see Camera::anchor) model origin, including the block's
/// position offset like `LevelRenderer`'s breaking pass. Crack UVs project from
/// block-local coordinates, so neither shift touches the texture.
fn overlay_origin(
    block_state_data: &BlockStateData,
    pos: &BlockPos,
    anchor: glam::DVec3,
) -> [f32; 3] {
    let model_offset = block_state_data.block_position_offset(pos.x, pos.z);
    (glam::DVec3::new(pos.x as f64, pos.y as f64, pos.z as f64) + model_offset - anchor)
        .as_vec3()
        .to_array()
}

/// Builds the crumbling overlay for a block by re-tessellating its model with
/// vanilla's per-face crack projection (`SheetedDecalTextureGenerator`). There
/// is no geometry inflation: the overlay sits exactly on the block and relies
/// on the pipeline's polygon offset to avoid z-fighting, matching vanilla.
/// Eternal: crack vertices as `EntityVertex`es: each face's raw projected
/// UVs moved by whole tiles into 0..1 (vanilla's shader wraps them per
/// fragment instead), V squeezed into one stage's row of the ten.
fn pack_overlay_vertices(built: &[OverlayVertex]) -> Vec<EntityVertex> {
    let face = if built.len().is_multiple_of(6) { 6 } else { 3 };
    built
        .chunks(face)
        .flat_map(|face| {
            let min = face
                .iter()
                .fold([f32::MAX; 2], |m, v| [m[0].min(v.uv[0]), m[1].min(v.uv[1])]);
            let tile = min.map(|m| (m + 1e-4).floor());
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(face[i.min(face.len() - 1)].position));
            let normal = eternal_models::entity_model::pack_normal((b - a).cross(c - a));
            face.iter().map(move |v| {
                let u = (v.uv[0] - tile[0]).clamp(0.0, 1.0);
                let w = (v.uv[1] - tile[1]).clamp(0.0, 1.0) / STAGE_COUNT as f32;
                EntityVertex {
                    position: v.position,
                    tex_coords: [(u * 65535.0).round() as u16, (w * 65535.0).round() as u16],
                    normal,
                }
            })
        })
        .collect()
}

fn build_overlay_vertices(
    registry: BlockRenderView<'_>,
    state: BlockState,
    pos: &BlockPos,
    anchor: glam::DVec3,
) -> Vec<OverlayVertex> {
    let origin = overlay_origin(
        registry.block_state_table().block_state_data(state),
        pos,
        anchor,
    );
    let mut verts = Vec::new();

    let seed = ModelSeed::At([pos.x, pos.y, pos.z]);
    if let Some(quads) = registry.model_quads(state, seed) {
        for quad in quads {
            push_quad(&mut verts, origin, quad);
        }
    } else if registry.get_textures(state).is_some() {
        // Blocks rendered as a plain opaque cube (no baked model): crack a unit
        // cube.
        for dir in CUBE_FACE_DIRS {
            let (positions, _) = cube_face_geometry(dir);
            push_face(&mut verts, origin, &positions, dir);
        }
    }

    if verts.len() > MAX_OVERLAY_VERTS {
        tracing::warn!(
            "block overlay model emitted {} verts; capping at {MAX_OVERLAY_VERTS}",
            verts.len()
        );
        verts.truncate(MAX_OVERLAY_VERTS);
    }
    verts
}

fn push_quad(verts: &mut Vec<OverlayVertex>, origin: [f32; 3], quad: &BakedQuad) {
    // Vanilla `FaceBakery` stores the nearest cardinal for a quad without a
    // cull face, `UP` when it is degenerate.
    let dir = quad
        .cullface
        .or_else(|| direction_from_positions(&quad.positions))
        .unwrap_or(Direction::Up);
    push_face(verts, origin, &quad.positions, dir);
}

/// Emits one quad (two triangles, six vertices) with crack UVs projected from
/// the block-local vertex positions for `dir`, anchoring the crack pattern to
/// the block corner like vanilla's inverted block pose. The raw (possibly
/// negative) UVs are wrapped into the stage's atlas row by the fragment
/// shader, standing in for vanilla's REPEAT sampler.
fn push_face(
    verts: &mut Vec<OverlayVertex>,
    origin: [f32; 3],
    positions: &[[f32; 3]; 4],
    dir: Direction,
) {
    let local: [Vec3; 4] = std::array::from_fn(|i| Vec3::from_array(positions[i]));
    let world: [Vec3; 4] = std::array::from_fn(|i| Vec3::from_array(origin) + local[i]);
    let uv: [[f32; 2]; 4] = std::array::from_fn(|i| project_crack_uv(local[i], dir));

    for &idx in &[0usize, 1, 2, 0, 2, 3] {
        verts.push(OverlayVertex {
            position: world[idx].to_array(),
            uv: uv[idx],
        });
    }
}

/// Vanilla `SheetedDecalTextureGenerator`: project the world position onto the
/// crack plane for `dir` (`rotateY(π)`, `rotateX(-π/2)`, then the face
/// rotation), taking `(-x, -y)` as the texture coordinate (texture scale 1.0).
fn project_crack_uv(world: Vec3, dir: Direction) -> [f32; 2] {
    let mut p = Quat::from_rotation_y(PI) * world;
    p = Quat::from_rotation_x(-FRAC_PI_2) * p;
    p = face_rotation(dir) * p;
    [-p.x, -p.y]
}

/// `Direction.getRotation()` (Direction.java:157).
fn face_rotation(dir: Direction) -> Quat {
    match dir {
        Direction::Down => Quat::from_rotation_x(PI),
        Direction::Up => Quat::IDENTITY,
        Direction::North => Quat::from_rotation_x(FRAC_PI_2) * Quat::from_rotation_z(PI),
        Direction::South => Quat::from_rotation_x(FRAC_PI_2),
        Direction::West => Quat::from_rotation_x(FRAC_PI_2) * Quat::from_rotation_z(FRAC_PI_2),
        Direction::East => Quat::from_rotation_x(FRAC_PI_2) * Quat::from_rotation_z(-FRAC_PI_2),
    }
}

fn load_destroy_atlas(
    device: &rhi::backend::Device,
    resources: &dyn ResourceManager,
) -> rhi::backend::Texture {
    const STAGE_TEXTURES: [ResourceId; STAGE_COUNT as usize] = [
        resource_id!("minecraft:textures/block/destroy_stage_0.png"),
        resource_id!("minecraft:textures/block/destroy_stage_1.png"),
        resource_id!("minecraft:textures/block/destroy_stage_2.png"),
        resource_id!("minecraft:textures/block/destroy_stage_3.png"),
        resource_id!("minecraft:textures/block/destroy_stage_4.png"),
        resource_id!("minecraft:textures/block/destroy_stage_5.png"),
        resource_id!("minecraft:textures/block/destroy_stage_6.png"),
        resource_id!("minecraft:textures/block/destroy_stage_7.png"),
        resource_id!("minecraft:textures/block/destroy_stage_8.png"),
        resource_id!("minecraft:textures/block/destroy_stage_9.png"),
    ];
    let mut atlas_pixels = Vec::new();
    let mut tile_size = 16u32;

    for key in &STAGE_TEXTURES {
        if let Some((pixels, w, _h)) = util::load_asset_png(resources, key) {
            tile_size = w;
            atlas_pixels.extend_from_slice(&pixels);
        } else {
            atlas_pixels.extend(std::iter::repeat_n(
                0u8,
                (tile_size * tile_size * 4) as usize,
            ));
        }
    }

    let atlas_w = tile_size;
    let atlas_h = tile_size * STAGE_COUNT;

    let texture =
        util::create_sampled_texture(device, "destroy_atlas", &atlas_pixels, atlas_w, atlas_h);

    tracing::info!("Block overlay: loaded {STAGE_COUNT} destroy stages ({atlas_w}x{atlas_h})");

    texture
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
            // No inflation, so this camera-ward offset is what wins the depth
            // test. Mirror vanilla's constant-heavy crumbling offset (units 10,
            // slope 1): a large slope pulls edge-on side faces in front of
            // occluding neighbors.
            depth: Some(rhi::DepthState {
                bias: Some(rhi::DepthBias {
                    constant: -10,
                    slope: -1.0,
                }),
                ..rhi::DepthState::READ_ONLY
            }),
            blend: Some(rhi::BlendState {
                color: rhi::BlendComponent {
                    src: rhi::BlendFactor::DstColor,
                    dst: rhi::BlendFactor::SrcColor,
                },
                alpha: rhi::BlendComponent::REPLACE,
            }),
            ..rhi::RenderPipelineDesc::new(
                "block overlay",
                shader::include_shader!("block_overlay.vert"),
                shader::include_shader!("block_overlay.frag"),
                &[rhi::vertex_buffer!(OverlayVertex, [Float32x3, Float32x2])],
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn randomized_model_offset_moves_destroy_overlay_with_bamboo() {
        let block_state_table = eternal_world::block::BlockStateTable::native();
        let bamboo = block_state_table.find_state("bamboo", &[]);
        let block_state_data = block_state_table.block_state_data(bamboo);
        let pos = BlockPos::new(5, 64, -7);
        let origin = overlay_origin(block_state_data, &pos, glam::DVec3::ZERO);
        let offset = block_state_data.block_position_offset(pos.x, pos.z);

        assert_ne!(offset, glam::DVec3::ZERO);
        let block = glam::DVec3::new(pos.x as f64, pos.y as f64, pos.z as f64);
        assert_eq!(origin, (block + offset).as_vec3().to_array());
    }

    /// Each axis-aligned cube face must project to exactly one crack tile: its
    /// four corners span 1.0 in both texture axes (no axis collapse, scale 1).
    #[test]
    fn projection_maps_each_face_to_a_unit_tile() {
        let span = |xs: [f32; 4]| {
            let min = xs.iter().copied().fold(f32::INFINITY, f32::min);
            let max = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            max - min
        };
        for dir in CUBE_FACE_DIRS {
            let (positions, _) = cube_face_geometry(dir);
            let uv: [[f32; 2]; 4] =
                std::array::from_fn(|i| project_crack_uv(Vec3::from_array(positions[i]), dir));
            let us = std::array::from_fn(|i| uv[i][0]);
            let vs = std::array::from_fn(|i| uv[i][1]);
            assert!((span(us) - 1.0).abs() < 1e-4, "{dir:?} u span {}", span(us));
            assert!((span(vs) - 1.0).abs() < 1e-4, "{dir:?} v span {}", span(vs));
        }
    }

    /// Partial faces sample their own block-local sub-region of the crack
    /// tile, regardless of where the block sits in the world.
    #[test]
    fn partial_face_keeps_block_local_uvs() {
        let positions = [
            [6.0 / 16.0, 1.0, 6.0 / 16.0],
            [6.0 / 16.0, 1.0, 10.0 / 16.0],
            [10.0 / 16.0, 1.0, 10.0 / 16.0],
            [10.0 / 16.0, 1.0, 6.0 / 16.0],
        ];
        let mut near = Vec::new();
        let mut far = Vec::new();
        push_face(&mut near, [0.0; 3], &positions, Direction::Up);
        push_face(&mut far, [123.0, -40.0, 987.0], &positions, Direction::Up);

        // Up faces project u = x, v = z.
        for vert in &near {
            assert!((vert.uv[0] - vert.position[0]).abs() < 1e-4, "u != x");
            assert!((vert.uv[1] - vert.position[2]).abs() < 1e-4, "v != z");
        }
        for (a, b) in near.iter().zip(&far) {
            assert_eq!(a.uv, b.uv, "origin leaked into crack UVs");
        }
    }
}
