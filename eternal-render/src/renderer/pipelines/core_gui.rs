//! Eternal: a resource pack's core GUI shaders drawing the GUI, as vanilla
//! draws its text through `minecraft:shaders/core/text`, its fills through
//! `gui` and its sprites through `position_tex_color`. A server pack such as
//! MineTanki's lays its HUD out in them: `text` reads a glyph's colour as a
//! tag, its GUI position against the screen size it derives from `ProjMat`
//! and its page-local UV; `gui` hides fills by colour and position;
//! `position_tex_color` hides the hotbar and crosshair where the camera is.
//!
//! The overlay builds its quads as usual; for each program a pack above
//! vanilla overrides, [`super::menu_overlay`] draws that kind of quad
//! through here instead, in vanilla's vertex format and order (top left,
//! bottom left, bottom right, top right) with vanilla's GUI uniforms: the
//! orthographic `ProjMat` over the GUI-scaled screen and the `ModelViewMat`
//! that sits the GUI at z -11000.

use std::collections::HashMap;

use eternal_resources::{ResourceId, ResourceManager};
use eternal_shaderpack::core_shader::{self, Adapter, BLOCKS, CoreProgram, EXTRA_BLOCK_BASE};

use crate::renderer::{MAX_FRAMES_IN_FLIGHT, rhi, util};

/// Vanilla's GUI vertex: `POSITION_COLOR` for fills, `POSITION_TEX_COLOR`
/// for sprites and `POSITION_COLOR_TEX_LIGHTMAP` for text (the lightmap only
/// world text reads). A program reads the attributes it declares.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CoreVertex {
    pub pos: [f32; 3],
    /// Straight alpha, as vanilla's vertex colour.
    pub color: [f32; 4],
    pub uv: [f32; 2],
}

const VERTEX_BUFFERS: [rhi::VertexBufferLayout<'static>; 1] = [rhi::vertex_buffer!(
    CoreVertex,
    [Float32x3, Float32x4, Float32x2]
)];

const ADAPTER: Adapter = Adapter {
    decls: "layout(location = 0) in vec3 e_pos;\n\
            layout(location = 1) in vec4 e_color;\n\
            layout(location = 2) in vec2 e_uv0;\n",
    attributes: &[
        ("Position", "e_pos"),
        ("Color", "e_color"),
        ("UV0", "e_uv0"),
        // Full brightness, as vanilla's GUI text sends.
        ("UV2", "ivec2(240, 240)"),
    ],
    vertex_index: core_shader::QUAD_VERTEX_INDEX,
};

/// What the overlay draws through a pack's program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoreDraw {
    /// Glyphs from one font page: vanilla's `text`, or `text_intensity`
    /// (`IS_GRAYSCALE`) for a gray page.
    Text { colored: bool },
    /// A plain fill: `gui`.
    Fill,
    /// A sprite: `position_tex_color`, blended over or, for the crosshair,
    /// inverting.
    Sprite { invert: bool },
}

impl CoreDraw {
    pub const ALL: [Self; 5] = [
        Self::Text { colored: true },
        Self::Text { colored: false },
        Self::Fill,
        Self::Sprite { invert: false },
        Self::Sprite { invert: true },
    ];

    /// The core program's name and defines.
    fn program(self) -> (&'static str, &'static [(&'static str, &'static str)]) {
        match self {
            Self::Text { colored: true } => ("text", &[]),
            Self::Text { colored: false } => ("text", &[("IS_GRAYSCALE", "")]),
            Self::Fill => ("gui", &[]),
            Self::Sprite { .. } => ("position_tex_color", &[]),
        }
    }

    fn blend(self) -> rhi::BlendState {
        match self {
            // Vanilla's `CROSSHAIR`.
            Self::Sprite { invert: true } => rhi::BlendState::INVERT,
            // Vanilla's GUI and text pipelines blend `TRANSLUCENT`.
            _ => rhi::BlendState::TRANSLUCENT,
        }
    }
}

/// Bytes of the zeroed buffer behind blocks the renderer doesn't fill (the
/// translator's loose-uniform block, a pack's own blocks): the smallest
/// `maxUniformBufferRange` Vulkan allows.
pub(crate) const ZERO_BYTES: u64 = 16384;
/// Quads the index buffer starts with.
const INITIAL_QUADS: usize = 4096;
/// Vertices a frame's vertex buffer starts with.
const INITIAL_VERTICES: usize = 16384;

/// std140 sizes of vanilla's blocks, in [`BLOCKS`] order.
const BLOCK_BYTES: [u64; 5] = [48, 64, 160, 48, 32];

/// The values of a frame's GUI blocks.
#[derive(Clone, Copy, Debug)]
pub struct GuiFrame {
    /// Framebuffer pixels.
    pub screen: [f32; 2],
    pub gui_scale: f32,
    /// Vanilla's `GameTime`: the day's fraction of 24000 ticks.
    pub game_time: f32,
    pub menu_blur_radius: i32,
    /// Vanilla's `CameraBlockPos` and `CameraOffset` (the block less the
    /// camera): where the world's camera is, which a pack's GUI shader may
    /// read.
    pub camera_block: [i32; 3],
    pub camera_offset: [f32; 3],
}

/// The five blocks' bytes for `frame`, in [`BLOCKS`] order.
fn block_bytes(frame: &GuiFrame) -> [Vec<u8>; 5] {
    let floats = |values: &[f32]| bytemuck::cast_slice::<f32, u8>(values).to_vec();
    let scale = frame.gui_scale.max(1.0);
    let (w, h) = (frame.screen[0] / scale, frame.screen[1] / scale);
    // Globals: CameraBlockPos, GlintAlpha, CameraOffset, GameTime,
    // ScreenSize, MenuBlurRadius, UseRgss.
    let mut globals = vec![0u8; 48];
    globals[0..12].copy_from_slice(bytemuck::cast_slice(&frame.camera_block));
    globals[12..16].copy_from_slice(&1.0f32.to_le_bytes());
    globals[16..28].copy_from_slice(&floats(&frame.camera_offset));
    globals[28..32].copy_from_slice(&frame.game_time.to_le_bytes());
    globals[32..40].copy_from_slice(&floats(&frame.screen));
    globals[40..44].copy_from_slice(&frame.menu_blur_radius.to_le_bytes());
    // Projection: vanilla `CachedOrthoProjectionMatrixBuffer("gui", 1000,
    // 11000, invertY)`, `setOrtho(0, w, h, 0, 1000, 11000)`, column-major.
    let (near, far) = (1000.0f32, 11000.0f32);
    #[rustfmt::skip]
    let projection = floats(&[
        2.0 / w, 0.0, 0.0, 0.0,
        0.0, -2.0 / h, 0.0, 0.0,
        0.0, 0.0, -2.0 / (far - near), 0.0,
        -1.0, 1.0, -(far + near) / (far - near), 1.0,
    ]);
    // DynamicTransforms: ModelViewMat (z -11000), TextureMat, ColorModulator,
    // ModelOffset.
    #[rustfmt::skip]
    let transforms = floats(&[
        1.0, 0.0, 0.0, 0.0,  0.0, 1.0, 0.0, 0.0,  0.0, 0.0, 1.0, 0.0,  0.0, 0.0, -11000.0, 1.0,
        1.0, 0.0, 0.0, 0.0,  0.0, 1.0, 0.0, 0.0,  0.0, 0.0, 1.0, 0.0,  0.0, 0.0, 0.0, 1.0,
        1.0, 1.0, 1.0, 1.0,
        0.0, 0.0, 0.0, 0.0,
    ]);
    // Fog: none in the GUI.
    let fog = floats(&[
        0.0,
        0.0,
        0.0,
        0.0,
        f32::MAX,
        f32::MAX,
        f32::MAX,
        f32::MAX,
        f32::MAX,
        f32::MAX,
        0.0,
        0.0,
    ]);
    // Lighting: vanilla's `DIFFUSE_LIGHT_0` and `_1`.
    let l0 = glam::Vec3::new(0.2, 1.0, -0.7).normalize();
    let l1 = glam::Vec3::new(-0.2, 1.0, 0.7).normalize();
    let lighting = floats(&[l0.x, l0.y, l0.z, 0.0, l1.x, l1.y, l1.z, 0.0]);
    [globals, projection, transforms, fog, lighting]
}

/// A texture a program samples: a whole 2D texture, or one layer of an
/// array (a font page).
#[derive(Clone, Copy)]
pub struct CoreTexture {
    pub texture: rhi::backend::TextureHandle,
    /// The array layer and the array's format, for a page.
    pub layer: Option<(u32, rhi::TextureFormat)>,
    pub sampler: rhi::backend::Sampler,
}

/// A texture's bind group, and the layer view it made, if any.
struct Bound {
    view: Option<rhi::backend::TextureHandle>,
    group: rhi::backend::BindGroup,
}

impl CoreTexture {
    /// The same texture (and layer) as `other`.
    pub fn same(&self, other: &Self) -> bool {
        self.texture == other.texture && self.layer.map(|l| l.0) == other.layer.map(|l| l.0)
    }
}

impl Bound {
    fn destroy(self, device: &rhi::backend::Device) {
        self.group.destroy(device);
        if let Some(view) = self.view {
            device.destroy_layer_view(view);
        }
    }
}

struct FrameSlot {
    blocks: Vec<rhi::backend::Buffer>,
    block_group: rhi::backend::BindGroup,
    vertices: rhi::backend::Buffer,
    capacity: usize,
    used: usize,
    retired_buffers: Vec<rhi::backend::Buffer>,
    retired_groups: Vec<Bound>,
}

pub struct CoreGui {
    /// Each overridden draw's compiled program and pipeline.
    programs: HashMap<CoreDraw, (CoreProgram, rhi::backend::RenderPipeline)>,
    zero: rhi::backend::Buffer,
    zero_layout: rhi::backend::BindGroupLayout,
    zero_group: rhi::backend::BindGroup,
    sampler_layout: rhi::backend::BindGroupLayout,
    samplers: u32,
    block_layout: rhi::backend::BindGroupLayout,
    layout: rhi::backend::PipelineLayout,
    indices: rhi::backend::Buffer,
    index_quads: usize,
    frames: Vec<FrameSlot>,
    /// Bind groups by the texture they sample. A texture's handle can be
    /// reused once it's destroyed, so the groups are dropped whenever the
    /// overlay's textures change (`set_sources`).
    groups: Vec<(CoreTexture, Bound)>,
    sources: Vec<rhi::backend::TextureHandle>,
}

/// Reads `ns:path` from the resource stack as text.
pub(crate) fn read_text(resources: &dyn ResourceManager, id: &str) -> Option<String> {
    let (ns, path) = id.split_once(':')?;
    let id = ResourceId::from_parts(ns, path).ok()?;
    let resource = resources.get_resource(&id).ok()??;
    let bytes = resource.content().read_all().ok()?;
    String::from_utf8(bytes).ok()
}

/// Whether a pack above vanilla supplies `id`.
pub(crate) fn from_pack(resources: &dyn ResourceManager, id: &str) -> bool {
    let Some(Ok(id)) = id
        .split_once(':')
        .map(|(ns, path)| ResourceId::from_parts(ns, path))
    else {
        return false;
    };
    resources
        .get_resource(&id)
        .ok()
        .flatten()
        .is_some_and(|r| r.content().origin().name() != "vanilla")
}

/// Whether a pack above vanilla overrides core program `name`.
pub(crate) fn overridden(resources: &dyn ResourceManager, name: &str) -> bool {
    ["vsh", "fsh"]
        .iter()
        .any(|ext| from_pack(resources, &format!("minecraft:shaders/core/{name}.{ext}")))
}

fn compile(
    resources: &dyn ResourceManager,
    name: &str,
    defines: &[(&str, &str)],
) -> Result<CoreProgram, String> {
    compile_with(resources, name, defines, ADAPTER)
}

/// Core program `name` from the resource stack, compiled with `adapter`.
pub(crate) fn compile_with(
    resources: &dyn ResourceManager,
    name: &str,
    defines: &[(&str, &str)],
    adapter: Adapter,
) -> Result<CoreProgram, String> {
    let read = |id: &str| read_text(resources, id);
    let load = |ext: &str| -> Result<String, String> {
        let path = format!("minecraft:shaders/core/{name}.{ext}");
        let source = read(&path).ok_or_else(|| format!("{path} not found"))?;
        core_shader::expand_imports(&source, &path, &read).map_err(|e| e.to_string())
    };
    core_shader::compile_core(&load("vsh")?, &load("fsh")?, defines, adapter)
        .map_err(|e| format!("{name}: {e}"))
}

fn quad_indices(quads: usize) -> Vec<u32> {
    (0..quads as u32)
        .flat_map(|q| {
            let v = q * 4;
            [v, v + 1, v + 2, v, v + 2, v + 3]
        })
        .collect()
}

fn index_buffer(device: &rhi::backend::Device, quads: usize) -> rhi::backend::Buffer {
    let indices = quad_indices(quads);
    let mut buffer = rhi::backend::Buffer::new(
        device,
        "core_gui_indices",
        (indices.len() * 4) as u64,
        rhi::BufferUsages::INDEX,
        rhi::MemoryLocation::Host,
    );
    buffer.write(bytemuck::cast_slice(&indices));
    buffer
}

fn vertex_buffer(device: &rhi::backend::Device, vertices: usize) -> rhi::backend::Buffer {
    rhi::backend::Buffer::new(
        device,
        "core_gui_vertices",
        (vertices * size_of::<CoreVertex>()) as u64,
        rhi::BufferUsages::VERTEX,
        rhi::MemoryLocation::Host,
    )
}

fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    draw: CoreDraw,
    program: &CoreProgram,
) -> Result<rhi::backend::RenderPipeline, String> {
    let desc = rhi::RenderPipelineDesc {
        blend: Some(draw.blend()),
        // The GUI sits on the far plane (z -11000 in 1000..11000).
        depth_clamp: true,
        ..rhi::RenderPipelineDesc::new(
            draw.program().0,
            bytemuck::cast_slice(&program.vertex),
            bytemuck::cast_slice(&program.fragment),
            &VERTEX_BUFFERS,
        )
    };
    rhi::backend::try_create_render_pipeline(device, targets, layout, &desc)
}

impl CoreGui {
    /// The programs a pack above vanilla overrides among `text`, `gui` and
    /// `position_tex_color`; `None` when it overrides none of them. A program
    /// that doesn't compile is logged and left to vanilla's drawing.
    pub fn load(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
    ) -> Option<Self> {
        let mut compiled = Vec::new();
        for draw in CoreDraw::ALL {
            let (name, defines) = draw.program();
            if !overridden(resources, name) {
                continue;
            }
            match compile(resources, name, defines) {
                Ok(program) => compiled.push((draw, program)),
                Err(error) => tracing::warn!("Resource pack's core shader failed: {error}"),
            }
        }
        if compiled.is_empty() {
            return None;
        }
        let samplers = compiled
            .iter()
            .map(|(_, p)| p.samplers.len())
            .max()
            .unwrap_or(0)
            .max(1) as u32;
        let extra = compiled
            .iter()
            .flat_map(|(_, p)| &p.extra_blocks)
            .map(|(_, binding)| binding + 1)
            .max()
            .unwrap_or(EXTRA_BLOCK_BASE)
            .max(EXTRA_BLOCK_BASE);

        let stages = rhi::ShaderStages::VERTEX_FRAGMENT;
        let mut zero = rhi::backend::Buffer::new(
            device,
            "core_gui_zero",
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
            &[zero_layout, sampler_layout, block_layout],
            None,
        );
        let mut programs = HashMap::new();
        for (draw, program) in compiled {
            match create_pipeline(device, targets, layout, draw, &program) {
                Ok(pipeline) => {
                    programs.insert(draw, (program, pipeline));
                }
                Err(error) => tracing::warn!("Resource pack's core shader failed: {error}"),
            }
        }
        let frames = (0..MAX_FRAMES_IN_FLIGHT)
            .map(|_| {
                let blocks: Vec<_> = BLOCK_BYTES
                    .iter()
                    .map(|&bytes| {
                        rhi::backend::Buffer::new(
                            device,
                            "core_gui_block",
                            bytes,
                            rhi::BufferUsages::UNIFORM,
                            rhi::MemoryLocation::Host,
                        )
                    })
                    .collect();
                let bindings: Vec<_> = (0..extra)
                    .map(|binding| match BLOCKS.iter().find(|(_, b)| *b == binding) {
                        Some(&(_, b)) => util::uniform_binding(
                            binding,
                            &blocks[b as usize],
                            BLOCK_BYTES[b as usize],
                        ),
                        None => util::uniform_binding(binding, &zero, ZERO_BYTES),
                    })
                    .collect();
                let block_group = device.create_bind_group(block_layout, &bindings);
                FrameSlot {
                    blocks,
                    block_group,
                    vertices: vertex_buffer(device, INITIAL_VERTICES),
                    capacity: INITIAL_VERTICES,
                    used: 0,
                    retired_buffers: Vec::new(),
                    retired_groups: Vec::new(),
                }
            })
            .collect();
        let names: Vec<_> = programs.keys().map(|d| format!("{d:?}")).collect();
        tracing::info!(
            "Resource pack's core GUI shaders loaded: {}",
            names.join(", ")
        );
        Some(Self {
            programs,
            zero,
            zero_layout,
            zero_group,
            sampler_layout,
            samplers,
            block_layout,
            layout,
            indices: index_buffer(device, INITIAL_QUADS),
            index_quads: INITIAL_QUADS,
            frames,
            groups: Vec::new(),
            sources: Vec::new(),
        })
    }

    /// Whether `draw` goes through a pack's program.
    pub fn draws(&self, draw: CoreDraw) -> bool {
        self.programs.contains_key(&draw)
    }

    /// Rebuilds the pipelines for new targets.
    pub fn recreate_pipelines(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        for (&draw, (program, pipeline)) in &mut self.programs {
            match create_pipeline(device, targets, self.layout, draw, program) {
                Ok(new) => std::mem::replace(pipeline, new).destroy(device),
                Err(error) => tracing::warn!("Resource pack's core shader failed: {error}"),
            }
        }
    }

    /// Starts a frame slot's first overlay draw, after its fence: what it
    /// retired then is no longer in use, and its vertices start over.
    pub fn begin_frame(&mut self, device: &rhi::backend::Device, frame: usize) {
        let slot = &mut self.frames[frame];
        util::destroy_buffers(device, &mut slot.retired_buffers);
        for bound in slot.retired_groups.drain(..) {
            bound.destroy(device);
        }
        slot.used = 0;
    }

    /// Writes the frame's GUI blocks.
    pub fn write_blocks(&mut self, frame: usize, values: &GuiFrame) {
        let slot = &mut self.frames[frame];
        for (buffer, bytes) in slot.blocks.iter_mut().zip(block_bytes(values)) {
            buffer.write(&bytes);
        }
    }

    /// The textures the overlay samples now; when they've changed since the
    /// last call, the groups of the old ones are retired to `frame`.
    pub fn set_sources(&mut self, frame: usize, sources: &[rhi::backend::TextureHandle]) {
        if self.sources != sources {
            let retired = &mut self.frames[frame].retired_groups;
            retired.extend(self.groups.drain(..).map(|(_, bound)| bound));
            self.sources = sources.to_vec();
        }
    }

    /// The bind group sampling `texture` for every sampler, made on first use.
    fn group(
        &mut self,
        device: &rhi::backend::Device,
        texture: CoreTexture,
    ) -> Option<rhi::backend::BindGroup> {
        if let Some((_, bound)) = self.groups.iter().find(|(t, _)| t.same(&texture)) {
            return Some(bound.group);
        }
        let (view, handle) = match texture.layer {
            Some((layer, format)) => {
                match device.create_layer_view(texture.texture, format, layer, false) {
                    Ok(view) => (Some(view), view),
                    Err(error) => {
                        tracing::warn!("{error}");
                        return None;
                    }
                }
            }
            None => (None, texture.texture),
        };
        let bindings: Vec<_> = (0..self.samplers)
            .flat_map(|s| {
                util::texture_binding(handle, texture.sampler).map(|(b, r)| (b + 2 * s, r))
            })
            .collect();
        let group = device.create_bind_group(self.sampler_layout, &bindings);
        self.groups.push((texture, Bound { view, group }));
        Some(group)
    }

    /// Draws `vertices` (4 per quad, vanilla's order) through `draw`'s
    /// program, sampling `texture` (any texture for a program that samples
    /// none, as set 1 is in its layout). The caller has set the scissor; this
    /// leaves its own pipeline, bind groups and buffers bound.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        draw: CoreDraw,
        texture: CoreTexture,
        vertices: &[CoreVertex],
    ) {
        let quads = vertices.len() / 4;
        let Some(pipeline) = self.programs.get(&draw).map(|(_, p)| *p) else {
            return;
        };
        if quads == 0 {
            return;
        }
        let Some(group) = self.group(device, texture) else {
            return;
        };
        if quads > self.index_quads {
            let grown = quads.next_power_of_two().max(self.index_quads * 2);
            let old = std::mem::replace(&mut self.indices, index_buffer(device, grown));
            self.frames[frame].retired_buffers.push(old);
            self.index_quads = grown;
        }
        let slot = &mut self.frames[frame];
        let end = slot.used + vertices.len();
        if end > slot.capacity {
            let grown = end.next_power_of_two().max(slot.capacity * 2);
            let old = std::mem::replace(&mut slot.vertices, vertex_buffer(device, grown));
            slot.retired_buffers.push(old);
            slot.capacity = grown;
            slot.used = 0;
        }
        let start = slot.used;
        slot.vertices.write_at(
            start * size_of::<CoreVertex>(),
            bytemuck::cast_slice(vertices),
        );
        slot.used += vertices.len();

        pass.set_pipeline(&pipeline);
        pass.set_bind_groups(0, &[self.zero_group, group, slot.block_group]);
        pass.set_vertex_buffer_at(
            0,
            slot.vertices.handle(),
            (start * size_of::<CoreVertex>()) as u64,
        );
        pass.set_index_buffer(self.indices.handle());
        pass.draw_indexed((quads * 6) as u32, 1, 0, 0, 0);
    }

    pub fn destroy(mut self, device: &rhi::backend::Device) {
        for frame in 0..self.frames.len() {
            self.begin_frame(device, frame);
        }
        for (_, bound) in self.groups.drain(..) {
            bound.destroy(device);
        }
        for slot in self.frames.drain(..) {
            for buffer in slot.blocks {
                buffer.destroy(device);
            }
            slot.block_group.destroy(device);
            slot.vertices.destroy(device);
        }
        for (_, (_, pipeline)) in self.programs.drain() {
            pipeline.destroy(device);
        }
        self.indices.destroy(device);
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
    fn gui_projection_gives_the_scaled_screen() {
        let blocks = block_bytes(&GuiFrame {
            screen: [1920.0, 1080.0],
            gui_scale: 3.0,
            game_time: 0.25,
            menu_blur_radius: 5,
            camera_block: [10, 64, -3],
            camera_offset: [-0.25, 0.0, -0.75],
        });
        let proj: &[f32] = bytemuck::cast_slice(&blocks[1]);
        // A pack reads the GUI size as 2 / |ProjMat[0][0]|.
        assert!((2.0 / proj[0].abs() - 640.0).abs() < 1e-3);
        assert!((2.0 / proj[5].abs() - 360.0).abs() < 1e-3);
        assert_eq!(proj[15], 1.0);
        // (0, 0) maps to the top left, OpenGL's y up.
        let mv: &[f32] = bytemuck::cast_slice(&blocks[2][..64]);
        let z = mv[14];
        let clip = [proj[12], proj[13], proj[10] * z + proj[14], 1.0];
        assert_eq!(&clip[..2], &[-1.0, 1.0]);
        assert!((clip[2] - 1.0).abs() < 1e-4);
        let globals: &[i32] = bytemuck::cast_slice(&blocks[0][..12]);
        assert_eq!(globals, [10, 64, -3]);
        for (bytes, size) in blocks.iter().zip(BLOCK_BYTES) {
            assert_eq!(bytes.len() as u64, size);
        }
    }

    #[test]
    fn quads_index_as_two_triangles() {
        assert_eq!(quad_indices(2), [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
    }
}
