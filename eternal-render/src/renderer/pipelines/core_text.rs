//! Eternal: a resource pack's core `text` shader drawing the GUI's text, as
//! vanilla draws every glyph through `minecraft:shaders/core/text`. A
//! server pack such as MineTanki's lays its HUD out in that shader: it reads
//! a glyph's colour as a tag, its GUI position against the screen size it
//! derives from `ProjMat`, and its page-local UV.
//!
//! The overlay builds its glyph quads as usual; with a pack's text shader
//! loaded, [`super::menu_overlay`] draws each run of them through here
//! instead, in vanilla's vertex format and order (`BakedSheetGlyph`: top
//! left, bottom left, bottom right, top right) with vanilla's GUI uniforms:
//! the orthographic `ProjMat` over the GUI-scaled screen and the
//! `ModelViewMat` that sits the GUI at z -11000.

use std::collections::HashMap;

use crate::renderer::{MAX_FRAMES_IN_FLIGHT, rhi, util};
use crate::resources::{ResourceId, ResourceManager};
use crate::shaderpack::core_shader::{self, Adapter, BLOCKS, CoreProgram, EXTRA_BLOCK_BASE};

/// Vanilla's GUI vertex for text: `POSITION_COLOR_TEX_LIGHTMAP` without the
/// lightmap, which only world text reads.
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
};

/// Bytes of the zeroed buffer behind blocks the renderer doesn't fill (the
/// translator's loose-uniform block, a pack's own blocks): the smallest
/// `maxUniformBufferRange` Vulkan allows.
const ZERO_BYTES: u64 = 16384;
/// Glyph quads the index buffer starts with.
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
}

/// The five blocks' bytes for `frame`, in [`BLOCKS`] order.
fn block_bytes(frame: &GuiFrame) -> [Vec<u8>; 5] {
    let floats = |values: &[f32]| bytemuck::cast_slice::<f32, u8>(values).to_vec();
    let scale = frame.gui_scale.max(1.0);
    let (w, h) = (frame.screen[0] / scale, frame.screen[1] / scale);
    // Globals: CameraBlockPos, GlintAlpha, CameraOffset, GameTime,
    // ScreenSize, MenuBlurRadius, UseRgss.
    let mut globals = vec![0u8; 48];
    globals[12..16].copy_from_slice(&1.0f32.to_le_bytes());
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

struct Page {
    view: rhi::backend::TextureHandle,
    group: rhi::backend::BindGroup,
}

struct FrameSlot {
    blocks: Vec<rhi::backend::Buffer>,
    block_group: rhi::backend::BindGroup,
    vertices: rhi::backend::Buffer,
    capacity: usize,
    used: usize,
    retired_buffers: Vec<rhi::backend::Buffer>,
    retired_pages: Vec<Page>,
}

/// The two compiled programs: vanilla's `text` and `text_intensity`
/// (`IS_GRAYSCALE`, for gray pages).
struct Programs {
    colored: CoreProgram,
    gray: CoreProgram,
}

pub struct CoreText {
    programs: Programs,
    zero: rhi::backend::Buffer,
    zero_layout: rhi::backend::BindGroupLayout,
    zero_group: rhi::backend::BindGroup,
    sampler_layout: rhi::backend::BindGroupLayout,
    samplers: u32,
    block_layout: rhi::backend::BindGroupLayout,
    layout: rhi::backend::PipelineLayout,
    /// Colored, then gray.
    pipelines: [rhi::backend::RenderPipeline; 2],
    indices: rhi::backend::Buffer,
    index_quads: usize,
    frames: Vec<FrameSlot>,
    /// Font pages by (colored, layer), and the arrays they're views of.
    pages: HashMap<(bool, u32), Page>,
    page_sources: [rhi::backend::TextureHandle; 2],
}

/// Reads `ns:path` from the resource stack as text.
fn read_text(resources: &dyn ResourceManager, id: &str) -> Option<String> {
    let (ns, path) = id.split_once(':')?;
    let id = ResourceId::from_parts(ns, path).ok()?;
    let resource = resources.get_resource(&id).ok()??;
    let bytes = resource.content().read_all().ok()?;
    String::from_utf8(bytes).ok()
}

/// Whether a pack above vanilla supplies `id`.
fn from_pack(resources: &dyn ResourceManager, id: &str) -> bool {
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

fn compile(
    resources: &dyn ResourceManager,
    defines: &[(&str, &str)],
) -> Result<CoreProgram, String> {
    let read = |id: &str| read_text(resources, id);
    let load = |ext: &str| -> Result<String, String> {
        let path = format!("minecraft:shaders/core/text.{ext}");
        let source = read(&path).ok_or_else(|| format!("{path} not found"))?;
        core_shader::expand_imports(&source, &path, &read).map_err(|e| e.to_string())
    };
    core_shader::compile_core(&load("vsh")?, &load("fsh")?, defines, ADAPTER)
        .map_err(|e| e.to_string())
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
        "core_text_indices",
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
        "core_text_vertices",
        (vertices * size_of::<CoreVertex>()) as u64,
        rhi::BufferUsages::VERTEX,
        rhi::MemoryLocation::Host,
    )
}

fn create_pipelines(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    programs: &Programs,
) -> Result<[rhi::backend::RenderPipeline; 2], String> {
    let make = |program: &CoreProgram, label: &str| {
        let desc = rhi::RenderPipelineDesc {
            // Vanilla's `TEXT` pipeline blends `TRANSLUCENT`.
            blend: Some(rhi::BlendState::TRANSLUCENT),
            // The GUI sits on the far plane (z -11000 in 1000..11000).
            depth_clamp: true,
            ..rhi::RenderPipelineDesc::new(
                label,
                bytemuck::cast_slice(&program.vertex),
                bytemuck::cast_slice(&program.fragment),
                &VERTEX_BUFFERS,
            )
        };
        rhi::backend::try_create_render_pipeline(device, targets, layout, &desc)
    };
    let colored = make(&programs.colored, "core text")?;
    match make(&programs.gray, "core text intensity") {
        Ok(gray) => Ok([colored, gray]),
        Err(error) => {
            colored.destroy(device);
            Err(error)
        }
    }
}

impl CoreText {
    /// The pack's text programs, when a pack above vanilla overrides
    /// `text.vsh` or `text.fsh`; `None` otherwise, or when they don't
    /// compile (logged), leaving vanilla's text.
    pub fn load(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
    ) -> Option<Self> {
        let overridden = from_pack(resources, "minecraft:shaders/core/text.vsh")
            || from_pack(resources, "minecraft:shaders/core/text.fsh");
        if !overridden {
            return None;
        }
        let programs = match (
            compile(resources, &[]),
            compile(resources, &[("IS_GRAYSCALE", "")]),
        ) {
            (Ok(colored), Ok(gray)) => Programs { colored, gray },
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!("Resource pack's core text shader failed: {error}");
                return None;
            }
        };
        let samplers = programs
            .colored
            .samplers
            .len()
            .max(programs.gray.samplers.len())
            .max(1) as u32;
        let extra = programs
            .colored
            .extra_blocks
            .iter()
            .chain(&programs.gray.extra_blocks)
            .map(|(_, binding)| binding + 1)
            .max()
            .unwrap_or(EXTRA_BLOCK_BASE)
            .max(EXTRA_BLOCK_BASE);

        let stages = rhi::ShaderStages::VERTEX_FRAGMENT;
        let mut zero = rhi::backend::Buffer::new(
            device,
            "core_text_zero",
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
        let pipelines = match create_pipelines(device, targets, layout, &programs) {
            Ok(pipelines) => pipelines,
            Err(error) => {
                tracing::warn!("Resource pack's core text shader failed: {error}");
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
                let blocks: Vec<_> = BLOCK_BYTES
                    .iter()
                    .map(|&bytes| {
                        rhi::backend::Buffer::new(
                            device,
                            "core_text_block",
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
                    retired_pages: Vec::new(),
                }
            })
            .collect();
        tracing::info!("Resource pack's core text shader loaded");
        Some(Self {
            programs,
            zero,
            zero_layout,
            zero_group,
            sampler_layout,
            samplers,
            block_layout,
            layout,
            pipelines,
            indices: index_buffer(device, INITIAL_QUADS),
            index_quads: INITIAL_QUADS,
            frames,
            pages: HashMap::new(),
            page_sources: Default::default(),
        })
    }

    /// Rebuilds the pipelines for new targets.
    pub fn recreate_pipelines(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        match create_pipelines(device, targets, self.layout, &self.programs) {
            Ok(pipelines) => {
                for old in std::mem::replace(&mut self.pipelines, pipelines) {
                    old.destroy(device);
                }
            }
            Err(error) => tracing::warn!("Resource pack's core text shader failed: {error}"),
        }
    }

    /// Starts a frame slot's first overlay draw, after its fence: what it
    /// retired then is no longer in use, and its vertices start over.
    pub fn begin_frame(&mut self, device: &rhi::backend::Device, frame: usize) {
        let slot = &mut self.frames[frame];
        util::destroy_buffers(device, &mut slot.retired_buffers);
        for page in slot.retired_pages.drain(..) {
            page.group.destroy(device);
            device.destroy_layer_view(page.view);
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

    /// The bind group sampling `layer` of the `colored` glyph array `array`,
    /// made on first use. Views of an array that's since been replaced are
    /// retired to `frame`.
    fn page(
        &mut self,
        device: &rhi::backend::Device,
        frame: usize,
        colored: bool,
        layer: u32,
        array: rhi::backend::TextureHandle,
        sampler: rhi::backend::Sampler,
    ) -> Option<rhi::backend::BindGroup> {
        let kind = usize::from(colored);
        if self.page_sources[kind] != array {
            let stale: Vec<_> = self
                .pages
                .keys()
                .filter(|(c, _)| *c == colored)
                .copied()
                .collect();
            for key in stale {
                if let Some(page) = self.pages.remove(&key) {
                    self.frames[frame].retired_pages.push(page);
                }
            }
            self.page_sources[kind] = array;
        }
        if let Some(page) = self.pages.get(&(colored, layer)) {
            return Some(page.group);
        }
        let format = if colored {
            rhi::TextureFormat::Rgba8Unorm
        } else {
            rhi::TextureFormat::R8Unorm
        };
        let view = match device.create_layer_view(array, format, layer) {
            Ok(view) => view,
            Err(error) => {
                tracing::warn!("{error}");
                return None;
            }
        };
        let bindings: Vec<_> = (0..self.samplers)
            .flat_map(|s| util::texture_binding(view, sampler).map(|(b, r)| (b + 2 * s, r)))
            .collect();
        let group = device.create_bind_group(self.sampler_layout, &bindings);
        self.pages.insert((colored, layer), Page { view, group });
        Some(group)
    }

    /// Draws `vertices` (4 per glyph quad, vanilla's order) from one page.
    /// The caller has set the scissor; this leaves its own pipeline, bind
    /// groups and buffers bound.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        colored: bool,
        layer: u32,
        array: rhi::backend::TextureHandle,
        sampler: rhi::backend::Sampler,
        vertices: &[CoreVertex],
    ) {
        let quads = vertices.len() / 4;
        if quads == 0 {
            return;
        }
        let Some(page) = self.page(device, frame, colored, layer, array, sampler) else {
            return;
        };
        if quads > self.index_quads {
            let grown = (quads.next_power_of_two()).max(self.index_quads * 2);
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

        pass.set_pipeline(&self.pipelines[usize::from(!colored)]);
        pass.set_bind_groups(0, &[self.zero_group, page, slot.block_group]);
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
        for (_, page) in self.pages.drain() {
            page.group.destroy(device);
            device.destroy_layer_view(page.view);
        }
        for slot in self.frames.drain(..) {
            for buffer in slot.blocks {
                buffer.destroy(device);
            }
            slot.block_group.destroy(device);
            slot.vertices.destroy(device);
        }
        for pipeline in &mut self.pipelines {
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
        for (bytes, size) in blocks.iter().zip(BLOCK_BYTES) {
            assert_eq!(bytes.len() as u64, size);
        }
    }

    #[test]
    fn quads_index_as_two_triangles() {
        assert_eq!(quad_indices(2), [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
    }
}
