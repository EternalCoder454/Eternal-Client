//! Eternal: a resource pack's core `item` shader drawing the world's items,
//! as vanilla draws every item model through `minecraft:shaders/core/item`.
//! A server pack such as MineTanki's builds its world out of item displays
//! and reshapes them there: it reads an item's tint as a marker, its light,
//! the camera's block and its quads' corners, and moves, recolours or
//! re-projects what it marks (a garage, an arena's ground and sky).
//!
//! The item meshes and their per-copy instances stay as they are; the pack's
//! program reads them through an adapter that rebuilds vanilla's vertex:
//! `Position` relative to the camera, `Color` the copy's tint, `UV1` no
//! overlay, `UV2` the packed light, `Normal` in world space. The blocks hold
//! vanilla's world values: the view as `ModelViewMat`, the projection, the
//! fog, the level's light directions and the camera's block and offset.

use eternal_resources::ResourceManager;
use eternal_shaderpack::core_shader::{Adapter, BLOCKS, CoreProgram, EXTRA_BLOCK_BASE};

use crate::renderer::pipelines::core_gui::{self, ZERO_BYTES};
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, rhi, util};

/// The item mesh's vertex and instance inputs, as `item_entity.rs` lays them
/// out ([`super::item_entity::ITEM_VERTEX_BUFFERS`]); the tint palette in set
/// 3, as the item pipelines' set 2; the eye in the adapter's own block.
const DECLS: &str = "\
layout(location = 0) in vec3 e_position;
layout(location = 1) in vec2 e_uv;
layout(location = 3) in vec4 e_normal;
layout(location = 4) in uint e_tint_index;
layout(location = 5) in vec4 e_model0;
layout(location = 6) in vec4 e_model1;
layout(location = 7) in vec4 e_model2;
layout(location = 8) in vec4 e_model3;
layout(location = 9) in vec3 e_normal0;
layout(location = 10) in vec3 e_normal1;
layout(location = 11) in vec3 e_normal2;
layout(location = 12) in float e_light;
layout(location = 13) in uvec2 e_tint_slice;
layout(set = 3, binding = 0, std430) readonly buffer EternalItemTints {
    uint e_item_tints[];
};
layout(std140, set = 2, binding = 7) uniform EternalItemFrame {
    vec4 e_eye;
};
vec4 eternal_item_tint() {
    if (e_tint_index >= e_tint_slice.y) {
        return vec4(1.0);
    }
    uint c = e_item_tints[e_tint_slice.x + e_tint_index];
    return vec4(float((c >> 16) & 255u), float((c >> 8) & 255u), float(c & 255u),
        float((c >> 24) & 255u)) / 255.0;
}
int eternal_item_corner() {
    int index = int(gl_VertexIndex);
    int k = index % 6;
    int corner = k == 3 ? 2 : (k == 4 ? 3 : (k == 5 ? 0 : k));
    return (index / 6) * 4 + corner;
}
";

const ADAPTER: Adapter = Adapter {
    decls: DECLS,
    attributes: &[
        (
            "Position",
            "(mat4(e_model0, e_model1, e_model2, e_model3) * vec4(e_position, 1.0)).xyz - e_eye.xyz",
        ),
        ("Color", "eternal_item_tint()"),
        ("UV0", "e_uv"),
        // Vanilla `OverlayTexture.NO_OVERLAY`.
        ("UV1", "ivec2(0, 10)"),
        (
            "UV2",
            "ivec2(int(e_light + 0.5) % 256, int(e_light + 0.5) / 256)",
        ),
        (
            "Normal",
            "normalize(mat3(e_normal0, e_normal1, e_normal2) * e_normal.xyz)",
        ),
    ],
    // The meshes draw each quad as two triangles, corners 0 1 2 2 3 0.
    vertex_index: "eternal_item_corner()",
};

/// The adapter's own block: the eye relative to the anchor.
const EYE_BINDING: u32 = 7;
/// std140 sizes of vanilla's blocks, in [`BLOCKS`] order.
const BLOCK_BYTES: [u64; 5] = [48, 64, 160, 48, 32];

/// The world's values for a frame's item blocks.
#[derive(Clone, Copy, Debug)]
pub struct CoreItemFrame {
    /// The rotation-only view (with its bob), vanilla's `ModelViewMat`.
    pub view: glam::Mat4,
    /// The OpenGL-convention projection.
    pub projection: glam::Mat4,
    /// The eye relative to `anchor`.
    pub eye: glam::Vec3,
    /// The render anchor, vanilla's `CameraBlockPos`.
    pub anchor: [i32; 3],
    /// Vanilla's `Fog` block: colour, environmental start and end, render
    /// distance start and end, sky end, clouds end.
    pub fog: [f32; 10],
    pub game_time: f32,
    pub screen: [f32; 2],
}

fn block_bytes(frame: &CoreItemFrame) -> [Vec<u8>; 5] {
    let floats = |values: &[f32]| bytemuck::cast_slice::<f32, u8>(values).to_vec();
    let mut globals = vec![0u8; 48];
    globals[0..12].copy_from_slice(bytemuck::cast_slice(&frame.anchor));
    globals[12..16].copy_from_slice(&1.0f32.to_le_bytes());
    // Vanilla's `CameraOffset`: the camera's block less the camera.
    globals[16..28].copy_from_slice(&floats(&(-frame.eye).to_array()));
    globals[28..32].copy_from_slice(&frame.game_time.to_le_bytes());
    globals[32..40].copy_from_slice(&floats(&frame.screen));
    let projection = floats(&frame.projection.to_cols_array());
    let mut transforms = floats(&frame.view.to_cols_array());
    transforms.extend(floats(&glam::Mat4::IDENTITY.to_cols_array()));
    transforms.extend(floats(&[1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0]));
    let mut fog = floats(&frame.fog);
    fog.resize(48, 0);
    // Vanilla `Lighting.Entry.LEVEL`, in world space.
    let l0 = glam::Vec3::new(0.2, 1.0, -0.7).normalize();
    let l1 = glam::Vec3::new(-0.2, 1.0, 0.7).normalize();
    let lighting = floats(&[l0.x, l0.y, l0.z, 0.0, l1.x, l1.y, l1.z, 0.0]);
    [globals, projection, transforms, fog, lighting]
}

/// Vanilla's `OverlayTexture`: red rows for hurt, white ones fading with
/// `x` for the white flash.
fn overlay_pixels() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16u32 {
            if y < 8 {
                pixels.extend([255, 0, 0, 0xB2]);
            } else {
                let alpha = ((1.0 - x as f32 / 15.0 * 0.75) * 255.0) as u8;
                pixels.extend([255, 255, 255, alpha]);
            }
        }
    }
    pixels
}

struct FrameSlot {
    blocks: Vec<rhi::backend::Buffer>,
    eye: rhi::backend::Buffer,
    group: rhi::backend::BindGroup,
}

/// The textures the item programs sample.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CoreItemTextures {
    pub atlas: rhi::backend::TextureHandle,
    pub atlas_sampler: rhi::backend::Sampler,
    pub lightmap: rhi::backend::TextureHandle,
    pub lightmap_sampler: rhi::backend::Sampler,
}

pub struct CoreItem {
    /// Cut-out, then translucent: vanilla's `ITEM_CUTOUT` and
    /// `ITEM_TRANSLUCENT`.
    programs: [(CoreProgram, rhi::backend::RenderPipeline); 2],
    zero: rhi::backend::Buffer,
    zero_layout: rhi::backend::BindGroupLayout,
    zero_group: rhi::backend::BindGroup,
    sampler_layout: rhi::backend::BindGroupLayout,
    samplers: u32,
    block_layout: rhi::backend::BindGroupLayout,
    layout: rhi::backend::PipelineLayout,
    frames: Vec<FrameSlot>,
    overlay: rhi::backend::Texture,
    overlay_sampler: rhi::backend::Sampler,
    /// The sampler group for the textures it was made for.
    textures: Option<(CoreItemTextures, rhi::backend::BindGroup)>,
    /// Groups replaced since, kept until no frame reads them.
    retired: Vec<Vec<rhi::backend::BindGroup>>,
    frame_values: Option<CoreItemFrame>,
}

fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    translucent: bool,
    program: &CoreProgram,
) -> Result<rhi::backend::RenderPipeline, String> {
    let desc = rhi::RenderPipelineDesc {
        cull_mode: rhi::CullMode::Back,
        front_face: rhi::FrontFace::Ccw,
        depth: Some(rhi::DepthState::WRITE),
        blend: translucent.then_some(rhi::BlendState::OVER_REPLACE_ALPHA),
        ..rhi::RenderPipelineDesc::new(
            "core item",
            bytemuck::cast_slice(&program.vertex),
            bytemuck::cast_slice(&program.fragment),
            super::item_entity::ITEM_VERTEX_BUFFERS,
        )
    };
    rhi::backend::try_create_render_pipeline(device, targets, layout, &desc)
}

impl CoreItem {
    /// The pack's `item` program, when a pack above vanilla overrides it;
    /// `None` (with the reason logged) otherwise, leaving vanilla's drawing.
    pub fn load(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        tint_layout: rhi::backend::BindGroupLayout,
        resources: &dyn ResourceManager,
    ) -> Option<Self> {
        if !core_gui::overridden(resources, "item") {
            return None;
        }
        // Vanilla's item pipelines both cut out below 0.1.
        let defines = [("ALPHA_CUTOUT", "0.1")];
        let compile = || core_gui::compile_with(resources, "item", &defines, ADAPTER);
        let (cutout, translucent) = match (compile(), compile()) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!("Resource pack's core item shader failed: {error}");
                return None;
            }
        };
        let samplers = cutout.samplers.len().max(1) as u32;
        let extra = cutout
            .extra_blocks
            .iter()
            .map(|(_, binding)| binding + 1)
            .max()
            .unwrap_or(EXTRA_BLOCK_BASE)
            .max(EXTRA_BLOCK_BASE);
        let stages = rhi::ShaderStages::VERTEX_FRAGMENT;
        let mut zero = rhi::backend::Buffer::new(
            device,
            "core_item_zero",
            ZERO_BYTES,
            rhi::BufferUsages::UNIFORM,
            rhi::MemoryLocation::Host,
        );
        zero.write(&vec![0u8; ZERO_BYTES as usize]);
        let zero_layout = rhi::backend::create_bind_group_layout(
            device,
            &[rhi::BindGroupLayoutEntry::uniform(stages)],
        );
        let zero_group =
            device.create_bind_group(zero_layout, &[util::uniform_binding(0, &zero, ZERO_BYTES)]);
        let sampler_entries: Vec<_> = (0..samplers)
            .flat_map(|_| {
                [
                    rhi::BindGroupLayoutEntry::texture(stages),
                    rhi::BindGroupLayoutEntry::sampler(stages),
                ]
            })
            .collect();
        let sampler_layout = rhi::backend::create_bind_group_layout(device, &sampler_entries);
        let block_entries = vec![rhi::BindGroupLayoutEntry::uniform(stages); extra as usize];
        let block_layout = rhi::backend::create_bind_group_layout(device, &block_entries);
        let layout = rhi::backend::create_pipeline_layout(
            device,
            &[zero_layout, sampler_layout, block_layout, tint_layout],
            None,
        );
        let pipeline = |translucent: bool, program: &CoreProgram| {
            create_pipeline(device, targets, layout, translucent, program)
        };
        let (cutout_pipeline, translucent_pipeline) =
            match (pipeline(false, &cutout), pipeline(true, &translucent)) {
                (Ok(a), Ok(b)) => (a, b),
                (a, b) => {
                    for p in [a, b] {
                        match p {
                            Ok(p) => p.destroy(device),
                            Err(error) => {
                                tracing::warn!("Resource pack's core item shader failed: {error}")
                            }
                        }
                    }
                    layout.destroy(device);
                    block_layout.destroy(device);
                    sampler_layout.destroy(device);
                    zero_group.destroy(device);
                    zero_layout.destroy(device);
                    zero.destroy(device);
                    return None;
                }
            };
        let frames = (0..MAX_FRAMES_IN_FLIGHT)
            .map(|_| {
                let uniform = |label, bytes| {
                    rhi::backend::Buffer::new(
                        device,
                        label,
                        bytes,
                        rhi::BufferUsages::UNIFORM,
                        rhi::MemoryLocation::Host,
                    )
                };
                let blocks: Vec<_> = BLOCK_BYTES
                    .iter()
                    .map(|&bytes| uniform("core_item_block", bytes))
                    .collect();
                let eye = uniform("core_item_eye", 16);
                let bindings: Vec<_> = (0..extra)
                    .map(|binding| match BLOCKS.iter().find(|(_, b)| *b == binding) {
                        Some(&(_, b)) => util::uniform_binding(
                            binding,
                            &blocks[b as usize],
                            BLOCK_BYTES[b as usize],
                        ),
                        None if binding == EYE_BINDING => util::uniform_binding(binding, &eye, 16),
                        None => util::uniform_binding(binding, &zero, ZERO_BYTES),
                    })
                    .collect();
                let group = device.create_bind_group(block_layout, &bindings);
                FrameSlot { blocks, eye, group }
            })
            .collect();
        let overlay =
            util::create_sampled_texture(device, "core_item_overlay", &overlay_pixels(), 16, 16);
        let overlay_sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);
        tracing::info!("Resource pack's core item shader loaded");
        Some(Self {
            programs: [
                (cutout, cutout_pipeline),
                (translucent, translucent_pipeline),
            ],
            zero,
            zero_layout,
            zero_group,
            sampler_layout,
            samplers,
            block_layout,
            layout,
            frames,
            overlay,
            overlay_sampler,
            textures: None,
            retired: (0..MAX_FRAMES_IN_FLIGHT).map(|_| Vec::new()).collect(),
            frame_values: None,
        })
    }

    pub fn recreate_pipelines(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        for (i, (program, pipeline)) in self.programs.iter_mut().enumerate() {
            match create_pipeline(device, targets, self.layout, i == 1, program) {
                Ok(new) => std::mem::replace(pipeline, new).destroy(device),
                Err(error) => tracing::warn!("Resource pack's core item shader failed: {error}"),
            }
        }
    }

    /// The world's values for this frame's draws.
    pub fn set_frame(&mut self, values: CoreItemFrame) {
        self.frame_values = Some(values);
    }

    /// What [`Self::set_frame`] last gave.
    pub fn frame(&self) -> Option<CoreItemFrame> {
        self.frame_values
    }

    /// Starts a frame slot after its fence: writes its blocks and frees the
    /// groups it retired. False when there are no values to draw with yet.
    pub fn begin_frame(
        &mut self,
        device: &rhi::backend::Device,
        frame: usize,
        textures: CoreItemTextures,
    ) -> bool {
        for group in self.retired[frame].drain(..) {
            group.destroy(device);
        }
        let Some(values) = self.frame_values else {
            return false;
        };
        let slot = &mut self.frames[frame];
        for (buffer, bytes) in slot.blocks.iter_mut().zip(block_bytes(&values)) {
            buffer.write(&bytes);
        }
        slot.eye
            .write(bytemuck::cast_slice(&values.eye.extend(0.0).to_array()));
        if self.textures.as_ref().is_none_or(|(t, _)| *t != textures) {
            if let Some((_, old)) = self.textures.take() {
                self.retired[frame].push(old);
            }
            let names: Vec<&str> = self.programs[0]
                .0
                .samplers
                .iter()
                .map(|s| s.name.as_str())
                .collect();
            let bindings: Vec<_> = (0..self.samplers)
                .flat_map(|i| {
                    let (texture, sampler) = match names.get(i as usize).copied() {
                        Some("Sampler1") => (self.overlay.handle(), self.overlay_sampler),
                        Some("Sampler2") => (textures.lightmap, textures.lightmap_sampler),
                        _ => (textures.atlas, textures.atlas_sampler),
                    };
                    util::texture_binding(texture, sampler).map(|(b, r)| (b + 2 * i, r))
                })
                .collect();
            let group = device.create_bind_group(self.sampler_layout, &bindings);
            self.textures = Some((textures, group));
        }
        true
    }

    /// Binds the cut-out or translucent program with the frame's groups and
    /// `tints`, the item pipelines' tint palette group for the frame.
    pub fn bind(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        translucent: bool,
        tints: rhi::backend::BindGroup,
    ) -> bool {
        let Some((_, samplers)) = &self.textures else {
            return false;
        };
        pass.set_pipeline(&self.programs[usize::from(translucent)].1);
        pass.set_bind_groups(
            0,
            &[self.zero_group, *samplers, self.frames[frame].group, tints],
        );
        true
    }

    pub fn destroy(mut self, device: &rhi::backend::Device) {
        for groups in self.retired.drain(..) {
            for group in groups {
                group.destroy(device);
            }
        }
        if let Some((_, group)) = self.textures.take() {
            group.destroy(device);
        }
        for slot in self.frames.drain(..) {
            for buffer in slot.blocks {
                buffer.destroy(device);
            }
            slot.eye.destroy(device);
            slot.group.destroy(device);
        }
        for (_, pipeline) in self.programs {
            pipeline.destroy(device);
        }
        self.overlay.destroy(device);
        self.overlay_sampler.destroy(device);
        self.layout.destroy(device);
        self.block_layout.destroy(device);
        self.sampler_layout.destroy(device);
        self.zero_group.destroy(device);
        self.zero_layout.destroy(device);
        self.zero.destroy(device);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_matches_vanilla() {
        let pixels = overlay_pixels();
        // NO_OVERLAY (0, 10) leaves the colour alone.
        assert_eq!(&pixels[(10 * 16) * 4..][..4], &[255, 255, 255, 255]);
        // The hurt rows are translucent red.
        assert_eq!(&pixels[..4], &[255, 0, 0, 0xB2]);
    }

    #[test]
    fn blocks_hold_the_camera() {
        let blocks = block_bytes(&CoreItemFrame {
            view: glam::Mat4::IDENTITY,
            projection: glam::Mat4::IDENTITY,
            eye: glam::Vec3::new(0.25, 1.5, 0.75),
            anchor: [10, 64, -3],
            fog: [0.0; 10],
            game_time: 0.5,
            screen: [1280.0, 720.0],
        });
        let anchor: &[i32] = bytemuck::cast_slice(&blocks[0][..12]);
        assert_eq!(anchor, [10, 64, -3]);
        let offset: &[f32] = bytemuck::cast_slice(&blocks[0][16..28]);
        assert_eq!(offset, [-0.25, -1.5, -0.75]);
        for (bytes, size) in blocks.iter().zip(BLOCK_BYTES) {
            assert_eq!(bytes.len() as u64, size);
        }
    }
}
