//! Text drawn in the world, vanilla's `rendertype_text` family: name tags
//! ([`super::nameplate`]), sign text ([`super::sign_text`]) and text
//! displays ([`super::text_display`]) lay their glyphs out once as
//! [`LocalQuad`]s, place them with [`place_quads`] and draw through one
//! [`WorldTextPipeline`].

use eternal_text::font::{GlyphInfo, GlyphMap};
use eternal_text::text_span::TextSpan;
use glam::Vec3;

use crate::renderer::camera::CameraUniform;
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, rhi, shader, util};

pub const MAX_WORLD_TEXT_VERTS: usize = 65536;

/// Eternal: a quad's vertices, its corners; [`QUAD_INDICES`] makes them its
/// two triangles. Six vertices a quad, as these were, wrote half again the
/// bytes, every frame.
const QUAD_VERTS: usize = 4;

/// The two triangles of each quad, over its corners: 0, 1, 3 and 1, 2, 3.
const QUAD_INDICES: [u32; 6] = [0, 1, 3, 1, 2, 3];

/// Eternal: 32 bytes, where the layer, texture select, colour and light lane
/// were 48 as floats; written to the GPU every frame, text was 1.4 MB of
/// them in a busy hub.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct WorldTextVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    /// The colour as four 16-bit unorm channels, finer than the 8 bits it
    /// is drawn in.
    pub color: [u16; 4],
    /// Atlas layer in bits 0..16, texture select in 16..18 (see
    /// [`pack_flags`]), light in 18..26 as `sky << 4 | block`, and bit 26
    /// for an unlit lane.
    pub flags: u32,
}

impl WorldTextVertex {
    pub const BUFFER: rhi::VertexBufferLayout<'static> =
        rhi::vertex_buffer!(Self, [Float32x3, Float32x2, Unorm16x2, Unorm16x2, Uint32]);
}

const TEX_SHIFT: u32 = 16;
const LIGHT_SHIFT: u32 = 18;
const UNLIT_BIT: u32 = 1 << 26;
/// Eternal: a name tag's text written once for both passes: the see-through
/// pass draws it at half alpha, the depth-tested pass as written.
pub const SHARED_TAG_BIT: u32 = 1 << 27;

/// The vertex's `flags` for an atlas `layer`, a `tex` select (-1.0 none,
/// 0.0 the grey atlas, 1.0 the colour one) and a light `lane`
/// (`LightLevels::lane`, or negative for unlit).
fn pack_flags(layer: f32, tex: f32, lane: f32) -> u32 {
    select_flags(layer, tex) | light_flags(lane)
}

/// Eternal: [`pack_flags`]' atlas layer and texture select, which a glyph
/// keeps while its text is laid out.
fn select_flags(layer: f32, tex: f32) -> u32 {
    let tex_code = if tex < -0.5 {
        2
    } else if tex > 0.5 {
        1
    } else {
        0
    };
    (layer as u32 & 0xFFFF) | tex_code << TEX_SHIFT
}

/// Eternal: [`pack_flags`]' light, the same for every glyph of a text.
pub fn light_flags(lane: f32) -> u32 {
    if lane < 0.0 {
        UNLIT_BIT
    } else {
        // `block * 16 + sky * 4096`.
        let lane = lane as u32;
        let (block, sky) = ((lane & 0xFF) >> 4, lane >> 12);
        (sky << 4 | block) << LIGHT_SHIFT
    }
}

pub fn pack_color(color: [f32; 4]) -> [u16; 4] {
    color.map(pack_channel)
}

/// One colour channel as 16-bit unorm.
pub fn pack_channel(channel: f32) -> u16 {
    // `as` saturates, so out-of-range channels clamp.
    (channel * 65535.0 + 0.5) as u16
}

/// One frame's text: drawn over terrain, then depth-tested.
#[derive(Default)]
pub struct WorldTextVertices {
    pub see_through: Vec<WorldTextVertex>,
    /// Eternal: name tag text both passes draw ([`SHARED_TAG_BIT`]), laid
    /// out between the two lists so each pass is one run of the buffer.
    /// Empty under a shader pack, which reads vertex colours as they are.
    pub shared: Vec<WorldTextVertex>,
    pub depth_tested: Vec<WorldTextVertex>,
}

impl WorldTextVertices {
    /// Eternal: empties both lists, keeping their room for the next frame.
    pub fn clear(&mut self) {
        self.see_through.clear();
        self.shared.clear();
        self.depth_tested.clear();
    }

    pub fn len(&self) -> usize {
        self.see_through.len() + self.shared.len() + self.depth_tested.len()
    }
}

pub struct WorldTextPipeline {
    depth_tested_pipeline: rhi::backend::RenderPipeline,
    see_through_pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    font_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    camera_buffers: Vec<rhi::backend::Buffer>,
    font_set: rhi::backend::BindGroup,
    /// The shared [`Lightmap`]'s group, set 2.
    lightmap_set: rhi::backend::BindGroup,
    vertex_buffers: Vec<rhi::backend::Buffer>,
    /// Eternal: [`QUAD_INDICES`] for every quad the vertex buffers hold.
    /// `None` once destroyed.
    index_buffer: Option<rhi::backend::Buffer>,
    see_through_counts: Vec<u32>,
    depth_tested_counts: Vec<u32>,
    /// Eternal: where each frame's depth-tested run starts (the shared tag
    /// text, which the see-through run also covers).
    depth_tested_first: Vec<u32>,
    /// Eternal: each frame's runs of quads sharing a font page, see-through
    /// then depth-tested, for a shader pack's draw.
    runs: Vec<[Vec<TextRun>; 2]>,
    /// Eternal: which of the frame's see-through and depth-tested text a
    /// shader pack drew, which the late [`Self::draw`] leaves out.
    pack_drew: Vec<[bool; 2]>,
    /// Eternal: the font pages, for a pack's one-texture binding.
    font_textures: [rhi::backend::TextureHandle; 2],
    font_sampler: rhi::backend::Sampler,
    page_layout: rhi::backend::BindGroupLayout,
    /// Eternal: each font page's own view and group, `(layer, colour)`.
    pages: Vec<(
        (u32, bool),
        rhi::backend::TextureHandle,
        rhi::backend::BindGroup,
    )>,
}

/// Eternal: quads in a row on one font page, by vertex.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TextRun {
    first: u32,
    count: u32,
    /// The texture select: 0 grey, 1 colour, 2 none.
    tex: u32,
    layer: u32,
}

/// Eternal: `vertices`' runs of quads on one font page, from `offset`.
fn text_runs(vertices: &[WorldTextVertex], offset: u32, runs: &mut Vec<TextRun>) {
    runs.clear();
    for (quad, vertex) in vertices.iter().step_by(QUAD_VERTS).enumerate() {
        let tex = (vertex.flags >> TEX_SHIFT) & 3;
        let layer = if tex == 2 { 0 } else { vertex.flags & 0xFFFF };
        let first = offset + (quad * QUAD_VERTS) as u32;
        match runs.last_mut() {
            Some(run) if run.tex == tex && run.layer == layer => run.count += QUAD_VERTS as u32,
            _ => runs.push(TextRun {
                first,
                count: QUAD_VERTS as u32,
                tex,
                layer,
            }),
        }
    }
}

impl WorldTextPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        font_texture: rhi::backend::TextureHandle,
        font_color_texture: rhi::backend::TextureHandle,
        font_sampler: rhi::backend::Sampler,
        lightmap: &Lightmap,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let font_layout = rhi::backend::create_bind_group_layout(
            device,
            &[
                rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::FRAGMENT),
                rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::FRAGMENT),
                rhi::BindGroupLayoutEntry::sampler(rhi::ShaderStages::FRAGMENT),
            ],
        );
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, font_layout, lightmap.layout],
            None,
        );

        let depth_tested_pipeline = create_pipeline(device, targets, pipeline_layout, true);
        let see_through_pipeline = create_pipeline(device, targets, pipeline_layout, false);

        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            std::mem::size_of::<CameraUniform>() as u64,
            "world_text_camera",
        );

        let font_set = device.create_bind_group(
            font_layout,
            &[
                (0, rhi::backend::BindingResource::Texture(font_texture)),
                (
                    1,
                    rhi::backend::BindingResource::Texture(font_color_texture),
                ),
                (2, rhi::backend::BindingResource::Sampler(font_sampler)),
            ],
        );

        // Eternal: a busy hub's name tags rewrite about 1 MB here a frame.
        let vertex_buffers = (0..crate::renderer::MAX_FRAMES_IN_FLIGHT)
            .map(|_| {
                rhi::backend::Buffer::new(
                    device,
                    "world_text_vertices",
                    (MAX_WORLD_TEXT_VERTS * std::mem::size_of::<WorldTextVertex>()) as u64,
                    rhi::BufferUsages::VERTEX,
                    rhi::MemoryLocation::HostStream,
                )
            })
            .collect();

        let indices: Vec<u32> = (0..(MAX_WORLD_TEXT_VERTS / QUAD_VERTS) as u32)
            .flat_map(|quad| QUAD_INDICES.map(|corner| quad * QUAD_VERTS as u32 + corner))
            .collect();
        let index_buffer = rhi::backend::Buffer::with_data(
            device,
            "world_text_indices",
            bytemuck::cast_slice(&indices),
            rhi::BufferUsages::INDEX,
        );

        Self {
            depth_tested_pipeline,
            see_through_pipeline,
            pipeline_layout,
            camera_layout,
            font_layout,
            camera_sets,
            camera_buffers,
            font_set,
            lightmap_set: lightmap.group,
            vertex_buffers,
            index_buffer: Some(index_buffer),
            see_through_counts: vec![0; MAX_FRAMES_IN_FLIGHT],
            depth_tested_counts: vec![0; MAX_FRAMES_IN_FLIGHT],
            depth_tested_first: vec![0; MAX_FRAMES_IN_FLIGHT],
            runs: (0..MAX_FRAMES_IN_FLIGHT)
                .map(|_| Default::default())
                .collect(),
            pack_drew: vec![[false; 2]; MAX_FRAMES_IN_FLIGHT],
            font_textures: [font_texture, font_color_texture],
            font_sampler,
            page_layout: rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE),
            pages: Vec::new(),
        }
    }

    #[allow(dead_code)] // Eternal: `rebind_font_retiring` replaces it.
    pub fn rebind_font(
        &mut self,
        device: &rhi::backend::Device,
        font_texture: rhi::backend::TextureHandle,
        font_color_texture: rhi::backend::TextureHandle,
        font_sampler: rhi::backend::Sampler,
    ) {
        self.font_set.replace(
            device,
            self.font_layout,
            &[
                (0, rhi::backend::BindingResource::Texture(font_texture)),
                (
                    1,
                    rhi::backend::BindingResource::Texture(font_color_texture),
                ),
                (2, rhi::backend::BindingResource::Sampler(font_sampler)),
            ],
        );
    }

    /// Eternal: [`Self::rebind_font`] without waiting for the GPU; the old
    /// group is retired.
    pub fn rebind_font_retiring(
        &mut self,
        device: &rhi::backend::Device,
        font_texture: rhi::backend::TextureHandle,
        font_color_texture: rhi::backend::TextureHandle,
        font_sampler: rhi::backend::Sampler,
        retired: &mut util::Retired,
    ) {
        let group = device.create_bind_group(
            self.font_layout,
            &[
                (0, rhi::backend::BindingResource::Texture(font_texture)),
                (
                    1,
                    rhi::backend::BindingResource::Texture(font_color_texture),
                ),
                (2, rhi::backend::BindingResource::Sampler(font_sampler)),
            ],
        );
        let old = std::mem::replace(&mut self.font_set, group);
        retired.defer(move |device| old.destroy(device));
        self.font_textures = [font_texture, font_color_texture];
        self.font_sampler = font_sampler;
        let pages = std::mem::take(&mut self.pages);
        retired.defer(move |device| {
            for (_, view, group) in pages {
                group.destroy(device);
                device.destroy_layer_view(view);
            }
        });
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        let bytes = bytemuck::bytes_of(uniform);
        self.camera_buffers[frame].write(bytes);
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.depth_tested_pipeline.destroy(device);
        self.see_through_pipeline.destroy(device);
        self.depth_tested_pipeline = create_pipeline(device, targets, self.pipeline_layout, true);
        self.see_through_pipeline = create_pipeline(device, targets, self.pipeline_layout, false);
    }

    /// Uploads this frame's vertices, see-through first; past the buffer's
    /// room the last-pushed depth-tested quads are left out.
    pub fn prepare(&mut self, frame: usize, verts: &WorldTextVertices) {
        let see_through = verts.see_through.len();
        let room = |used: usize| (MAX_WORLD_TEXT_VERTS - used) / QUAD_VERTS * QUAD_VERTS;
        let shared = &verts.shared[..verts.shared.len().min(room(see_through))];
        let before_depth = see_through + shared.len();
        let depth_tested = &verts.depth_tested[..verts.depth_tested.len().min(room(before_depth))];
        self.see_through_counts[frame] = before_depth as u32;
        self.depth_tested_first[frame] = see_through as u32;
        self.depth_tested_counts[frame] = (shared.len() + depth_tested.len()) as u32;
        self.pack_drew[frame] = [false; 2];
        let [see_runs, depth_runs] = &mut self.runs[frame];
        text_runs(&verts.see_through, 0, see_runs);
        // A shader pack's lists: `shared` is empty under one.
        text_runs(depth_tested, before_depth as u32, depth_runs);
        // Eternal: both straight into the mapped buffer, one after the
        // other, where they were first copied into one list.
        let buffer = &mut self.vertex_buffers[frame];
        if see_through > 0 {
            buffer.write(bytemuck::cast_slice(&verts.see_through));
        }
        let size = std::mem::size_of::<WorldTextVertex>();
        if !shared.is_empty() {
            buffer.write_at(see_through * size, bytemuck::cast_slice(shared));
        }
        if !depth_tested.is_empty() {
            buffer.write_at(before_depth * size, bytemuck::cast_slice(depth_tested));
        }
    }

    /// Whether [`Self::draw`] has text to draw for `frame`.
    pub fn has_draws(&self, frame: usize) -> bool {
        self.index_buffer.is_some()
            && (self.see_through_counts[frame] > 0 || self.depth_tested_counts[frame] > 0)
    }

    /// Eternal: whether [`Self::draw`] has depth-tested text left after a
    /// shader pack's draw, so the pack's depth must be copied for it.
    pub fn late_depth_draws(&self, frame: usize) -> bool {
        self.index_buffer.is_some()
            && self.depth_tested_counts[frame] > 0
            && !self.pack_drew[frame][1]
    }

    /// Eternal: this frame's see-through (`see_through`) or depth-tested text
    /// through a shader pack's text geometry, whose pass `pass` is, its sets
    /// 0 to 2 bound: each run of quads with its font page as the pack's one
    /// texture (`white` for the untextured backgrounds). The late
    /// [`Self::draw`] then leaves it out.
    pub fn draw_pack(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        see_through: bool,
        pipeline: &rhi::backend::RenderPipeline,
        white: rhi::backend::BindGroup,
    ) {
        let Some(index_buffer) = &self.index_buffer else {
            return;
        };
        let runs = std::mem::take(&mut self.runs[frame][usize::from(!see_through)]);
        if runs.is_empty() {
            self.runs[frame][usize::from(!see_through)] = runs;
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, self.vertex_buffers[frame].handle());
        pass.set_index_buffer(index_buffer.handle());
        let indices = |verts: u32| verts / QUAD_VERTS as u32 * QUAD_INDICES.len() as u32;
        for run in &runs {
            let group = if run.tex == 2 {
                Some(white)
            } else {
                self.page_group(device, run.layer, run.tex == 1)
            };
            let Some(group) = group else {
                continue;
            };
            pass.set_bind_group(3, group);
            pass.draw_indexed(indices(run.count), 1, indices(run.first), 0, 0);
        }
        self.runs[frame][usize::from(!see_through)] = runs;
        self.pack_drew[frame][usize::from(!see_through)] = true;
    }

    /// Eternal: font page `layer`'s group, its grey page read as white
    /// with alpha, made on first use.
    fn page_group(
        &mut self,
        device: &rhi::backend::Device,
        layer: u32,
        colored: bool,
    ) -> Option<rhi::backend::BindGroup> {
        if let Some((_, _, group)) = self.pages.iter().find(|(key, ..)| *key == (layer, colored)) {
            return Some(*group);
        }
        let format = if colored {
            rhi::TextureFormat::Rgba8Unorm
        } else {
            rhi::TextureFormat::R8Unorm
        };
        let texture = self.font_textures[usize::from(colored)];
        let view = device
            .create_layer_view(texture, format, layer, !colored)
            .inspect_err(|e| tracing::warn!("{e}"))
            .ok()?;
        let group = util::create_texture_group(device, self.page_layout, view, self.font_sampler);
        self.pages.push(((layer, colored), view, group));
        Some(group)
    }

    pub fn draw(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        // Eternal: less what a shader pack drew.
        let [pack_see, pack_depth] = self.pack_drew[frame];
        let see_count = if pack_see {
            0
        } else {
            self.see_through_counts[frame]
        };
        let depth_count = if pack_depth {
            0
        } else {
            self.depth_tested_counts[frame]
        };

        let Some(index_buffer) = &self.index_buffer else {
            return;
        };
        if see_count == 0 && depth_count == 0 {
            return;
        }

        pass.set_vertex_buffer(0, self.vertex_buffers[frame].handle());
        pass.set_index_buffer(index_buffer.handle());
        // Six indices for each quad's four vertices.
        let indices = |verts: u32| verts / QUAD_VERTS as u32 * QUAD_INDICES.len() as u32;

        if see_count > 0 {
            pass.set_pipeline(&self.see_through_pipeline);
            pass.set_bind_groups(
                0,
                &[self.camera_sets[frame], self.font_set, self.lightmap_set],
            );
            pass.draw_indexed(indices(see_count), 1, 0, 0, 0);
        }

        if depth_count > 0 {
            pass.set_pipeline(&self.depth_tested_pipeline);
            pass.set_bind_groups(
                0,
                &[self.camera_sets[frame], self.font_set, self.lightmap_set],
            );
            let first = self.depth_tested_first[frame];
            pass.draw_indexed(indices(depth_count), 1, indices(first), 0, 0);
        }
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.camera_buffers);
        util::destroy_buffers(device, &mut self.vertex_buffers);
        if let Some(buffer) = self.index_buffer.take() {
            buffer.destroy(device);
        }
        self.depth_tested_pipeline.destroy(device);
        self.see_through_pipeline.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.font_set.destroy(device);
        for (_, view, group) in self.pages.drain(..) {
            group.destroy(device);
            device.destroy_layer_view(view);
        }
        self.page_layout.destroy(device);
        self.camera_layout.destroy(device);
        self.font_layout.destroy(device);
    }
}

fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    depth_tested: bool,
) -> rhi::backend::RenderPipeline {
    let (label, depth, vertex) = if depth_tested {
        (
            "world_text_depth",
            Some(rhi::DepthState::READ_ONLY),
            shader::include_shader!("world_text.vert").as_slice(),
        )
    } else {
        (
            "world_text_see_through",
            None,
            shader::include_shader!("world_text_see_through.vert").as_slice(),
        )
    };
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            cull_mode: rhi::CullMode::None,
            depth,
            blend: Some(rhi::BlendState::TRANSLUCENT),
            ..rhi::RenderPipelineDesc::new(
                label,
                vertex,
                shader::include_shader!("world_text.frag"),
                &[WorldTextVertex::BUFFER],
            )
        },
    )
}

/// Two triangles over `corners` (clockwise from the top-left), with the
/// glyph UVs `[u0, v0, u1, v1]`.
pub fn push_quad(
    verts: &mut Vec<WorldTextVertex>,
    corners: [Vec3; 4],
    [u0, v0, u1, v1]: [f32; 4],
    layer: f32,
    tex: f32,
    color: [f32; 4],
    light: f32,
) {
    if verts.len() + QUAD_VERTS > MAX_WORLD_TEXT_VERTS {
        return;
    }
    let (color, flags) = (pack_color(color), pack_flags(layer, tex, light));
    let vertex = |corner: usize, uv: [f32; 2]| WorldTextVertex {
        position: corners[corner].into(),
        uv,
        color,
        flags,
    };
    let quad = [
        vertex(0, [u0, v0]),
        vertex(1, [u1, v0]),
        vertex(2, [u1, v1]),
        vertex(3, [u0, v1]),
    ];
    verts.extend(quad);
}

/// Eternal: a glyph's quad laid out once in its text's own space (x right,
/// y down, in font pixels) with what its vertices carry packed, so a frame
/// only places it ([`place_quads`]). Laying out was already cached; what a
/// busy hub's frame still paid per glyph was four full corner transforms,
/// the colour and flags packed again and a bounds check per quad.
#[derive(Clone, Copy, Debug)]
pub struct LocalQuad {
    /// The top-left corner and size.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub uv: [f32; 4],
    /// [`WorldTextVertex::flags`]' atlas layer and texture select, no light.
    pub flags: u32,
}

impl LocalQuad {
    /// `glyph`'s quad with its top-left at `x`, `y`.
    pub fn glyph(x: f32, y: f32, glyph: &GlyphInfo) -> Self {
        Self {
            x,
            y,
            w: glyph.draw_w,
            h: glyph.draw_h,
            uv: glyph.uv_bounds(),
            flags: select_flags(
                glyph.atlas_layer as f32,
                if glyph.colored { 1.0 } else { 0.0 },
            ),
        }
    }
}

/// Eternal: an affine map from a text's own space to the world:
/// `origin + axis_x * x + axis_y * y`.
#[derive(Clone, Copy, Debug)]
pub struct TextPlane {
    pub origin: Vec3,
    pub axis_x: Vec3,
    pub axis_y: Vec3,
}

impl TextPlane {
    /// The plane `m` maps text-space z 0 to; `m` is affine.
    pub fn of(m: &glam::Mat4) -> Self {
        Self {
            origin: m.transform_point3(Vec3::ZERO),
            axis_x: m.transform_vector3(Vec3::X),
            axis_y: m.transform_vector3(Vec3::Y),
        }
    }

    /// The same plane moved by `dx`, `dy` in text space.
    pub fn shifted(&self, dx: f32, dy: f32) -> Self {
        Self {
            origin: self.origin + self.axis_x * dx + self.axis_y * dy,
            ..*self
        }
    }
}

/// Eternal: `glyphs`' quads ([`LocalQuad`] and packed colour, from `quad`)
/// placed by `plane`, their flags with `flags` (light, tag bits) added.
/// Like [`push_quad`], what doesn't fit under [`MAX_WORLD_TEXT_VERTS`] is
/// left out, here counted once instead of checked per quad. Corners are a
/// corner plus the plane's axes scaled by the quad's size, one transform a
/// quad where there were four.
#[inline]
pub fn place_quads<G>(
    verts: &mut Vec<WorldTextVertex>,
    plane: &TextPlane,
    glyphs: &[G],
    flags: u32,
    quad: impl Fn(&G) -> (LocalQuad, [u16; 4]),
) {
    let room = MAX_WORLD_TEXT_VERTS.saturating_sub(verts.len()) / QUAD_VERTS;
    let glyphs = &glyphs[..glyphs.len().min(room)];
    verts.reserve(glyphs.len() * QUAD_VERTS);
    let TextPlane {
        origin,
        axis_x,
        axis_y,
    } = *plane;
    for glyph in glyphs {
        let (q, color) = quad(glyph);
        let flags = q.flags | flags;
        let top_left = origin + axis_x * q.x + axis_y * q.y;
        let across = axis_x * q.w;
        let down = axis_y * q.h;
        let [u0, v0, u1, v1] = q.uv;
        let vertex = |position: Vec3, uv: [f32; 2]| WorldTextVertex {
            position: position.into(),
            uv,
            color,
            flags,
        };
        verts.extend([
            vertex(top_left, [u0, v0]),
            vertex(top_left + across, [u1, v0]),
            vertex(top_left + across + down, [u1, v1]),
            vertex(top_left + down, [u0, v1]),
        ]);
    }
}

/// `Font.width`.
pub fn spans_width(spans: &[TextSpan], glyph_map: &GlyphMap) -> f32 {
    spans_advance(spans, glyph_map).ceil()
}

/// `StringSplitter.stringWidth`: the unrounded advance.
pub fn spans_advance(spans: &[TextSpan], glyph_map: &GlyphMap) -> f32 {
    let mut w = 0.0f32;
    for span in spans {
        let font_set = glyph_map.font_set(span.font.as_deref());
        for ch in span.text.chars() {
            let gi = glyph_map.glyph_in(font_set, ch);
            w += gi.advance;
            if span.bold {
                w += gi.bold_offset;
            }
        }
    }
    w
}

#[cfg(test)]
mod tests {
    use bytemuck::Zeroable;
    use eternal_terrain::chunk::block_lighter::LightLevels;

    use super::*;

    #[test]
    fn flags_round_trip_light_and_select() {
        let lane = LightLevels::new(13, 5).lane();
        let flags = pack_flags(7.0, -1.0, lane);
        assert_eq!(flags & 0xFFFF, 7);
        assert_eq!(flags >> TEX_SHIFT & 3, 2);
        let light = flags >> LIGHT_SHIFT & 0xFF;
        assert_eq!((light >> 4, light & 15), (13, 5));
        assert_eq!(flags & UNLIT_BIT, 0);
        assert_eq!(pack_flags(0.0, 1.0, -1.0) >> TEX_SHIFT & 3, 1);
        assert_ne!(pack_flags(0.0, 0.0, -1.0) & UNLIT_BIT, 0);
    }

    #[test]
    fn colour_keeps_eight_bit_values() {
        for byte in 0..=255u32 {
            let packed = pack_color([byte as f32 / 255.0, 0.0, 0.0, 0.0])[0];
            let back = (f32::from(packed) / 65535.0 * 255.0).round() as u32;
            assert_eq!(back, byte);
        }
    }

    /// Eternal: a placed quad is the one `push_quad` wrote from corners
    /// transformed one by one, to float rounding.
    #[test]
    fn placed_quads_match_pushed_corners() {
        let plane = TextPlane {
            origin: Vec3::new(3.0, -2.0, 7.5),
            axis_x: Vec3::new(0.02, 0.0, -0.015),
            axis_y: Vec3::new(0.004, -0.025, 0.003),
        };
        let quad = LocalQuad {
            x: -12.5,
            y: 1.0,
            w: 5.0,
            h: 7.0,
            uv: [0.1, 0.2, 0.3, 0.4],
            flags: select_flags(3.0, 1.0),
        };
        let lane = LightLevels::new(9, 4).lane();
        let color = [0.25, 0.5, 1.0, 0.5];
        let at = |x: f32, y: f32| plane.origin + plane.axis_x * x + plane.axis_y * y;
        let mut pushed = Vec::new();
        push_quad(
            &mut pushed,
            [
                at(quad.x, quad.y),
                at(quad.x + quad.w, quad.y),
                at(quad.x + quad.w, quad.y + quad.h),
                at(quad.x, quad.y + quad.h),
            ],
            quad.uv,
            3.0,
            1.0,
            color,
            lane,
        );
        let mut placed = Vec::new();
        place_quads(&mut placed, &plane, &[quad], light_flags(lane), |&q| {
            (q, pack_color(color))
        });
        assert_eq!(placed.len(), pushed.len());
        for (a, b) in placed.iter().zip(&pushed) {
            assert_eq!((a.uv, a.color, a.flags), (b.uv, b.color, b.flags));
            let (a, b) = (Vec3::from(a.position), Vec3::from(b.position));
            assert!(a.distance(b) < 1e-5, "{a} vs {b}");
        }
    }

    /// Eternal: placing stops where the list is full, as `push_quad` does.
    #[test]
    fn placed_quads_stop_at_the_limit() {
        let plane = TextPlane {
            origin: Vec3::ZERO,
            axis_x: Vec3::X,
            axis_y: Vec3::NEG_Y,
        };
        let quad = LocalQuad {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
            uv: [0.0; 4],
            flags: 0,
        };
        let mut verts = vec![WorldTextVertex::zeroed(); MAX_WORLD_TEXT_VERTS - 2 * QUAD_VERTS];
        place_quads(&mut verts, &plane, &[quad; 5], 0, |&q| (q, [0; 4]));
        assert_eq!(verts.len(), MAX_WORLD_TEXT_VERTS);
    }

    #[test]
    fn vertex_is_32_bytes() {
        assert_eq!(std::mem::size_of::<WorldTextVertex>(), 32);
    }
}
