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

/// Eternal: the most quads a frame's text keeps, each list and all three
/// together: what 65,536 vertices held at four a quad.
pub const MAX_WORLD_TEXT_QUADS: usize = 16384;

/// The two triangles of each quad, over its corners: 0, 1, 3 and 1, 2, 3.
/// One instance a quad, so these are the whole index buffer.
const QUAD_INDICES: [u32; 6] = [0, 1, 3, 1, 2, 3];

/// Eternal: one quad, which the vertex shader expands to its four corners,
/// where four 32-byte vertices were written, and copied again into the
/// GPU's buffer: a busy hub's text was 1 MB of them built and 1 MB copied
/// a frame. 64 bytes; the UVs stay floats so they are the glyph's own.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct WorldTextQuad {
    /// The top-left corner (corner 0).
    pub corner: [f32; 3],
    /// Corner 1 less corner 0; corner 1 itself under [`EXPLICIT_BIT`].
    pub across: [f32; 3],
    /// Corner 3 less corner 0; corner 3 itself under [`EXPLICIT_BIT`].
    pub down: [f32; 3],
    /// `[u0, v0, u1, v1]`; under [`EXPLICIT_BIT`], corner 2 and a zero.
    pub uv: [f32; 4],
    /// The colour as four 16-bit unorm channels, finer than the 8 bits it
    /// is drawn in.
    pub color: [u16; 4],
    /// Atlas layer in bits 0..16, texture select in 16..18 (see
    /// [`pack_flags`]), light in 18..26 as `sky << 4 | block`, bit 26 for an
    /// unlit lane, then [`SHARED_TAG_BIT`] and [`EXPLICIT_BIT`].
    pub flags: u32,
}

/// Eternal: the quads' attributes, one set an instance.
const QUAD_ATTRIBUTES: [rhi::VertexAttribute; 7] = rhi::packed_attributes(
    0,
    [
        rhi::VertexFormat::Float32x3,
        rhi::VertexFormat::Float32x3,
        rhi::VertexFormat::Float32x3,
        rhi::VertexFormat::Float32x4,
        rhi::VertexFormat::Unorm16x2,
        rhi::VertexFormat::Unorm16x2,
        rhi::VertexFormat::Uint32,
    ],
);

impl WorldTextQuad {
    /// Eternal: one quad an instance; a shader pack's text program reads
    /// the same.
    pub const BUFFER: rhi::VertexBufferLayout<'static> = rhi::VertexBufferLayout {
        stride: std::mem::size_of::<Self>() as u32,
        step_mode: rhi::VertexStepMode::Instance,
        attributes: &QUAD_ATTRIBUTES,
    };

    /// Eternal: the quad's corners and their UVs, as `world_text.glsl`
    /// expands them: the same float additions in the same order.
    pub fn corners(&self) -> [([f32; 3], [f32; 2]); 4] {
        let [u0, v0, u1, v1] = self.uv;
        let (corner, across, down) = (
            Vec3::from(self.corner),
            Vec3::from(self.across),
            Vec3::from(self.down),
        );
        if self.flags & EXPLICIT_BIT != 0 {
            let third = Vec3::new(u0, v0, u1);
            return [corner, across, third, down].map(|p| (<[f32; 3]>::from(p), [0.0; 2]));
        }
        [
            (corner.into(), [u0, v0]),
            ((corner + across).into(), [u1, v0]),
            ((corner + across + down).into(), [u1, v1]),
            ((corner + down).into(), [u0, v1]),
        ]
    }
}

const TEX_SHIFT: u32 = 16;
const LIGHT_SHIFT: u32 = 18;
const UNLIT_BIT: u32 = 1 << 26;
/// Eternal: a name tag's text written once for both passes: the see-through
/// pass draws it at half alpha, the depth-tested pass as written.
pub const SHARED_TAG_BIT: u32 = 1 << 27;
/// Eternal: a quad given by its four corners ([`push_plain_quad`]), not a
/// corner and two edges: the backdrops, whose corners were each worked out
/// on their own and wouldn't add up bit for bit.
const EXPLICIT_BIT: u32 = 1 << 28;

/// The quad's `flags` for an atlas `layer`, a `tex` select (-1.0 none,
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

/// Eternal: one of a frame's quad lists, written straight into the frame's
/// mapped vertex buffer, where a `Vec` was built and then copied in; its
/// runs of quads on one font page are noted as it grows, for a shader
/// pack's draw, so nothing reads the mapped memory back.
pub struct QuadList<'a> {
    quads: &'a mut [WorldTextQuad],
    len: usize,
    runs: &'a mut Vec<TextRun>,
    /// Eternal: [`place_quads`] writes each quad with non-temporal stores
    /// ([`write_quad`]); only set when `quads` starts on a cache line.
    stream: bool,
}

impl<'a> QuadList<'a> {
    /// An empty list over `quads`, its room, noting its runs in `runs`;
    /// `stream` as [`QuadList::stream`].
    fn new(quads: &'a mut [WorldTextQuad], runs: &'a mut Vec<TextRun>, stream: bool) -> Self {
        runs.clear();
        Self {
            quads,
            len: 0,
            runs,
            stream,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The quads written.
    pub fn quads(&self) -> &[WorldTextQuad] {
        &self.quads[..self.len]
    }

    /// How many more quads fit.
    fn room(&self) -> usize {
        self.quads.len() - self.len
    }

    /// Writes `quad`, which the caller has checked fits.
    #[inline]
    fn push(&mut self, quad: WorldTextQuad) {
        let index = self.len;
        self.quads[index] = quad;
        self.len = index + 1;
        let (tex, layer) = run_key(quad.flags);
        match self.runs.last_mut() {
            Some(run) if run.tex == tex && run.layer == layer => run.count += 1,
            _ => self.runs.push(TextRun {
                first: index as u32,
                count: 1,
                tex,
                layer,
            }),
        }
    }
}

/// One frame's text: drawn over terrain, then depth-tested.
pub struct WorldTextQuads<'a> {
    pub see_through: QuadList<'a>,
    /// Eternal: name tag text both passes draw ([`SHARED_TAG_BIT`]), drawn
    /// after `see_through` and before `depth_tested`. Empty under a shader
    /// pack, which reads vertex colours as they are.
    pub shared: QuadList<'a>,
    pub depth_tested: QuadList<'a>,
}

impl WorldTextQuads<'_> {
    pub fn len(&self) -> usize {
        self.see_through.len() + self.shared.len() + self.depth_tested.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Eternal: the three lists' lengths, for [`WorldTextPipeline::prepare`].
    pub fn finish(self) -> [usize; 3] {
        if self.see_through.stream {
            store_fence();
        }
        [
            self.see_through.len(),
            self.shared.len(),
            self.depth_tested.len(),
        ]
    }
}

/// Eternal: where each list starts in a frame's buffer, in quads: each
/// has room for [`MAX_WORLD_TEXT_QUADS`], so none is moved to sit after
/// another. A pass draws its two lists with a draw each.
const SEE_THROUGH_BASE: u32 = 0;
const SHARED_BASE: u32 = MAX_WORLD_TEXT_QUADS as u32;
const DEPTH_TESTED_BASE: u32 = 2 * MAX_WORLD_TEXT_QUADS as u32;
const LIST_COUNT: usize = 3;
/// Eternal: a frame buffer's size, every list's room.
const BUFFER_BYTES: usize =
    LIST_COUNT * MAX_WORLD_TEXT_QUADS * std::mem::size_of::<WorldTextQuad>();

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
    /// Eternal: each frame's quads, its three lists' regions one after
    /// another ([`SEE_THROUGH_BASE`] and on), written in place.
    vertex_buffers: Vec<rhi::backend::Buffer>,
    /// Eternal: [`QUAD_INDICES`], one quad's. `None` once destroyed.
    index_buffer: Option<rhi::backend::Buffer>,
    /// Eternal: each frame's see-through, shared and depth-tested quads,
    /// past the buffer's room left out.
    counts: Vec<[u32; LIST_COUNT]>,
    /// Eternal: each frame's runs of quads sharing a font page, by list
    /// (see-through, shared, depth-tested), for a shader pack's draw.
    runs: Vec<[Vec<TextRun>; LIST_COUNT]>,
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
    /// Eternal: glyph quads written with non-temporal stores ([`write_quad`]);
    /// `ETERNAL_PERF_OFF=text_stream` writes them as plain stores, to compare.
    stream_quads: bool,
}

/// Eternal: quads in a row on one font page, by quad from their list's
/// start.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TextRun {
    first: u32,
    count: u32,
    /// The texture select: 0 grey, 1 colour, 2 none.
    tex: u32,
    layer: u32,
}

/// Eternal: the texture select and font page a quad's `flags` put it in,
/// which a [`TextRun`] shares; an untextured quad's page doesn't matter.
#[inline]
fn run_key(flags: u32) -> (u32, u32) {
    let tex = (flags >> TEX_SHIFT) & 3;
    let layer = if tex == 2 { 0 } else { flags & 0xFFFF };
    (tex, layer)
}

/// Eternal: `runs` cut to a list's first `len` quads.
fn truncate_runs(runs: &mut Vec<TextRun>, len: u32) {
    runs.retain(|run| run.first < len);
    if let Some(run) = runs.last_mut() {
        run.count = run.count.min(len - run.first);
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

        // Eternal: a busy hub's name tags write about half a megabyte here
        // a frame, straight from `place_quads`.
        let vertex_buffers = (0..crate::renderer::MAX_FRAMES_IN_FLIGHT)
            .map(|_| {
                rhi::backend::Buffer::new(
                    device,
                    "world_text_quads",
                    BUFFER_BYTES as u64,
                    rhi::BufferUsages::VERTEX,
                    rhi::MemoryLocation::HostStream,
                )
            })
            .collect();

        let index_buffer = rhi::backend::Buffer::with_data(
            device,
            "world_text_indices",
            bytemuck::cast_slice(&QUAD_INDICES),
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
            counts: vec![[0; LIST_COUNT]; MAX_FRAMES_IN_FLIGHT],
            runs: (0..MAX_FRAMES_IN_FLIGHT)
                .map(|_| Default::default())
                .collect(),
            pack_drew: vec![[false; 2]; MAX_FRAMES_IN_FLIGHT],
            font_textures: [font_texture, font_color_texture],
            font_sampler,
            page_layout: rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE),
            pages: Vec::new(),
            stream_quads: !rhi::perf_off("text_stream"),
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

    /// Eternal: `frame`'s lists to write the frame's text into, in its
    /// mapped buffer, which the GPU is done with; then [`Self::prepare`]
    /// with what [`WorldTextQuads::finish`] gives.
    pub fn begin(&mut self, frame: usize) -> WorldTextQuads<'_> {
        let bytes = &mut self.vertex_buffers[frame].mapped_bytes_mut()[..BUFFER_BYTES];
        // Eternal: every list starts a whole number of 64-byte quads in, so
        // each quad is one cache line when the mapping starts on one.
        let stream = self.stream_quads && bytes.as_ptr() as usize % 64 == 0;
        let quads: &mut [WorldTextQuad] = bytemuck::cast_slice_mut(bytes);
        let (see_through, rest) = quads.split_at_mut(MAX_WORLD_TEXT_QUADS);
        let (shared, depth_tested) = rest.split_at_mut(MAX_WORLD_TEXT_QUADS);
        let [see_runs, shared_runs, depth_runs] = &mut self.runs[frame];
        WorldTextQuads {
            see_through: QuadList::new(see_through, see_runs, stream),
            shared: QuadList::new(shared, shared_runs, stream),
            depth_tested: QuadList::new(depth_tested, depth_runs, stream),
        }
    }

    /// This frame's lists' lengths, see-through, shared, depth-tested;
    /// past [`MAX_WORLD_TEXT_QUADS`] in all the last-written shared, then
    /// depth-tested, quads are left out.
    pub fn prepare(&mut self, frame: usize, [see_through, shared, depth_tested]: [usize; 3]) {
        let room = |used: usize| MAX_WORLD_TEXT_QUADS.saturating_sub(used);
        let shared = shared.min(room(see_through));
        let depth_tested = depth_tested.min(room(see_through + shared));
        self.counts[frame] = [see_through as u32, shared as u32, depth_tested as u32];
        self.pack_drew[frame] = [false; 2];
        // A shader pack's lists: `shared` is empty under one.
        truncate_runs(&mut self.runs[frame][2], depth_tested as u32);
    }

    /// Whether [`Self::draw`] has text to draw for `frame`.
    pub fn has_draws(&self, frame: usize) -> bool {
        self.index_buffer.is_some() && self.counts[frame].iter().any(|&count| count > 0)
    }

    /// Eternal: whether [`Self::draw`] has depth-tested text left after a
    /// shader pack's draw, so the pack's depth must be copied for it.
    pub fn late_depth_draws(&self, frame: usize) -> bool {
        let [_, shared, depth_tested] = self.counts[frame];
        self.index_buffer.is_some() && shared + depth_tested > 0 && !self.pack_drew[frame][1]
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
        let (list, base) = if see_through {
            (0, SEE_THROUGH_BASE)
        } else {
            (2, DEPTH_TESTED_BASE)
        };
        let runs = std::mem::take(&mut self.runs[frame][list]);
        if runs.is_empty() {
            self.runs[frame][list] = runs;
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, self.vertex_buffers[frame].handle());
        pass.set_index_buffer(index_buffer.handle());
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
            draw_quads(pass, base + run.first, run.count);
        }
        self.runs[frame][list] = runs;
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
        let [see_through, shared, depth_tested] = self.counts[frame];
        let draw_see = !pack_see && see_through + shared > 0;
        let draw_depth = !pack_depth && shared + depth_tested > 0;

        let Some(index_buffer) = &self.index_buffer else {
            return;
        };
        if !draw_see && !draw_depth {
            return;
        }

        pass.set_vertex_buffer(0, self.vertex_buffers[frame].handle());
        pass.set_index_buffer(index_buffer.handle());

        // Eternal: each pass's two lists in the order one run of the buffer
        // had them: see-through then shared, shared then depth-tested.
        if draw_see {
            pass.set_pipeline(&self.see_through_pipeline);
            pass.set_bind_groups(
                0,
                &[self.camera_sets[frame], self.font_set, self.lightmap_set],
            );
            draw_quads(pass, SEE_THROUGH_BASE, see_through);
            draw_quads(pass, SHARED_BASE, shared);
        }

        if draw_depth {
            pass.set_pipeline(&self.depth_tested_pipeline);
            pass.set_bind_groups(
                0,
                &[self.camera_sets[frame], self.font_set, self.lightmap_set],
            );
            draw_quads(pass, SHARED_BASE, shared);
            draw_quads(pass, DEPTH_TESTED_BASE, depth_tested);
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

/// Eternal: `count` quads from quad `first` of the bound buffer, one
/// instance each over [`QUAD_INDICES`].
fn draw_quads(pass: &rhi::backend::RenderPassEncoder, first: u32, count: u32) {
    if count > 0 {
        pass.draw_indexed(QUAD_INDICES.len() as u32, count, 0, 0, first);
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
                &[WorldTextQuad::BUFFER],
            )
        },
    )
}

/// An untextured quad over `corners` (clockwise from the top-left): a
/// text's backdrop.
pub fn push_plain_quad(list: &mut QuadList<'_>, corners: [Vec3; 4], color: [f32; 4], light: f32) {
    if list.room() == 0 {
        return;
    }
    let [first, second, third, fourth] = corners;
    list.push(WorldTextQuad {
        corner: first.into(),
        across: second.into(),
        down: fourth.into(),
        uv: [third.x, third.y, third.z, 0.0],
        color: pack_color(color),
        flags: pack_flags(0.0, -1.0, light) | EXPLICIT_BIT,
    });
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
    /// [`WorldTextQuad::flags`]' atlas layer and texture select, no light.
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
/// What doesn't fit under [`MAX_WORLD_TEXT_QUADS`] is left out, counted
/// once instead of checked per quad. A quad is its top-left corner and
/// the plane's axes scaled by its size; the vertex shader adds them up.
#[inline]
pub fn place_quads<G>(
    list: &mut QuadList<'_>,
    plane: &TextPlane,
    glyphs: &[G],
    flags: u32,
    quad: impl Fn(&G) -> (LocalQuad, [u16; 4]),
) {
    let count = glyphs.len().min(list.room());
    let TextPlane {
        origin,
        axis_x,
        axis_y,
    } = *plane;
    // Eternal: written through the free slice, the run under way kept in
    // hand and noted once at the end, where [`QuadList::push`] checked the
    // index and looked the last run up again for every glyph of a busy
    // hub's tags. The runs come out as pushing each quad would note them.
    let start = list.len;
    let stream = list.stream;
    let out = &mut list.quads[start..start + count];
    let mut run = list.runs.pop();
    for (index, (slot, glyph)) in (start as u32..).zip(out.iter_mut().zip(&glyphs[..count])) {
        let (q, color) = quad(glyph);
        let quad_flags = q.flags | flags;
        let top_left = origin + axis_x * q.x + axis_y * q.y;
        write_quad(
            slot,
            WorldTextQuad {
                corner: top_left.into(),
                across: (axis_x * q.w).into(),
                down: (axis_y * q.h).into(),
                uv: q.uv,
                color,
                flags: quad_flags,
            },
            stream,
        );
        let (tex, layer) = run_key(quad_flags);
        match &mut run {
            Some(current) if current.tex == tex && current.layer == layer => current.count += 1,
            _ => {
                list.runs.extend(run.take());
                run = Some(TextRun {
                    first: index,
                    count: 1,
                    tex,
                    layer,
                });
            }
        }
    }
    list.runs.extend(run);
    list.len = start + count;
}

/// Eternal: `quad` written into `slot`, under `stream` as four 16-byte
/// non-temporal stores. A busy hub's tags write a quarter of a megabyte of
/// glyph quads a frame into cached memory nothing on the CPU reads again:
/// plain stores read each line in first (read for ownership) and leave it
/// in cache for the GPU to snoop out; streamed, a quad's whole line goes
/// straight to memory as one write. The bytes are the same.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn write_quad(slot: &mut WorldTextQuad, quad: WorldTextQuad, stream: bool) {
    use std::arch::x86_64::{__m128i, _mm_setr_epi32, _mm_stream_si128};
    if !stream {
        *slot = quad;
        return;
    }
    let WorldTextQuad {
        corner: [cx, cy, cz],
        across: [ax, ay, az],
        down: [dx, dy, dz],
        uv: [u0, v0, u1, v1],
        color: [r, g, b, a],
        flags,
    } = quad;
    // Little-endian, as the struct lays its fields out: two `u16`s a word.
    let word = |x: f32| x.to_bits() as i32;
    let pair = |low: u16, high: u16| (u32::from(low) | u32::from(high) << 16) as i32;
    let lanes = (slot as *mut WorldTextQuad).cast::<__m128i>();
    // SAFETY: `stream` is only set for a list whose quads start on a 64-byte
    // line (`WorldTextPipeline::begin`), so each of a quad's four 16-byte
    // lanes is aligned and inside `slot`. `store_fence` orders the stores
    // before the frame is handed to the GPU.
    unsafe {
        _mm_stream_si128(
            lanes,
            _mm_setr_epi32(word(cx), word(cy), word(cz), word(ax)),
        );
        _mm_stream_si128(
            lanes.add(1),
            _mm_setr_epi32(word(ay), word(az), word(dx), word(dy)),
        );
        _mm_stream_si128(
            lanes.add(2),
            _mm_setr_epi32(word(dz), word(u0), word(v0), word(u1)),
        );
        _mm_stream_si128(
            lanes.add(3),
            _mm_setr_epi32(word(v1), pair(r, g), pair(b, a), flags as i32),
        );
    }
}

/// Eternal: other targets write the quad as it is.
#[cfg(not(target_arch = "x86_64"))]
#[inline(always)]
fn write_quad(slot: &mut WorldTextQuad, quad: WorldTextQuad, _stream: bool) {
    *slot = quad;
}

/// Eternal: makes [`write_quad`]'s streamed stores visible before the frame
/// is submitted; they are weakly ordered against later stores.
fn store_fence() {
    #[cfg(target_arch = "x86_64")]
    #[allow(unused_unsafe)]
    // SAFETY: SSE is part of x86_64's baseline.
    unsafe {
        std::arch::x86_64::_mm_sfence();
    };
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

    /// The four-vertex layout quads replaced, and how it was written, to
    /// check the quads against.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct OldVertex {
        position: [f32; 3],
        uv: [f32; 2],
        color: [u16; 4],
        flags: u32,
    }

    /// The old `push_quad`.
    fn old_push_quad(
        verts: &mut Vec<OldVertex>,
        corners: [Vec3; 4],
        [u0, v0, u1, v1]: [f32; 4],
        layer: f32,
        tex: f32,
        color: [f32; 4],
        light: f32,
    ) {
        let (color, flags) = (pack_color(color), pack_flags(layer, tex, light));
        let vertex = |corner: usize, uv: [f32; 2]| OldVertex {
            position: corners[corner].into(),
            uv,
            color,
            flags,
        };
        verts.extend([
            vertex(0, [u0, v0]),
            vertex(1, [u1, v0]),
            vertex(2, [u1, v1]),
            vertex(3, [u0, v1]),
        ]);
    }

    /// The old `place_quads`, without its limit.
    fn old_place_quads(
        verts: &mut Vec<OldVertex>,
        plane: &TextPlane,
        glyphs: &[(LocalQuad, [u16; 4])],
        flags: u32,
    ) {
        let TextPlane {
            origin,
            axis_x,
            axis_y,
        } = *plane;
        for &(q, color) in glyphs {
            let flags = q.flags | flags;
            let top_left = origin + axis_x * q.x + axis_y * q.y;
            let across = axis_x * q.w;
            let down = axis_y * q.h;
            let [u0, v0, u1, v1] = q.uv;
            let vertex = |position: Vec3, uv: [f32; 2]| OldVertex {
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

    /// The old `text_runs`, by vertex from `offset`.
    fn old_text_runs(vertices: &[OldVertex], offset: u32) -> Vec<TextRun> {
        let mut runs: Vec<TextRun> = Vec::new();
        for (quad, vertex) in vertices.iter().step_by(4).enumerate() {
            let tex = (vertex.flags >> TEX_SHIFT) & 3;
            let layer = if tex == 2 { 0 } else { vertex.flags & 0xFFFF };
            let first = offset + (quad * 4) as u32;
            match runs.last_mut() {
                Some(run) if run.tex == tex && run.layer == layer => run.count += 4,
                _ => runs.push(TextRun {
                    first,
                    count: 4,
                    tex,
                    layer,
                }),
            }
        }
        runs
    }

    /// The quads' corners as the old vertices, the explicit bit, which
    /// the old flags lacked, dropped.
    fn expanded(quads: &[WorldTextQuad]) -> Vec<OldVertex> {
        quads
            .iter()
            .flat_map(|quad| {
                quad.corners().map(|(position, uv)| OldVertex {
                    position,
                    uv,
                    color: quad.color,
                    flags: quad.flags & !EXPLICIT_BIT,
                })
            })
            .collect()
    }

    /// Bit for bit, so a sign of zero or a last bit counts.
    fn assert_same(a: &[OldVertex], b: &[OldVertex]) {
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(b) {
            let bits = |v: &OldVertex| {
                (
                    v.position.map(f32::to_bits),
                    v.uv.map(f32::to_bits),
                    v.color,
                    v.flags,
                )
            };
            assert_eq!(bits(a), bits(b), "{a:?} vs {b:?}");
        }
    }

    fn storage() -> (Vec<WorldTextQuad>, Vec<TextRun>) {
        (
            vec![WorldTextQuad::zeroed(); MAX_WORLD_TEXT_QUADS],
            Vec::new(),
        )
    }

    fn planes() -> [TextPlane; 3] {
        [
            TextPlane {
                origin: Vec3::new(3.0, -2.0, 7.5),
                axis_x: Vec3::new(0.02, 0.0, -0.015),
                axis_y: Vec3::new(0.004, -0.025, 0.003),
            },
            TextPlane {
                origin: Vec3::new(-1234.567, 70.123, 0.001),
                axis_x: Vec3::new(-0.024_9, 0.000_3, 0.001_7),
                axis_y: Vec3::new(0.000_1, -0.025, -0.000_2),
            },
            TextPlane::of(
                &(glam::Mat4::from_translation(Vec3::new(17.3, 64.9, -201.7))
                    * glam::Mat4::from_rotation_y(0.7)
                    * glam::Mat4::from_scale(Vec3::splat(-0.025))),
            ),
        ]
    }

    fn glyphs() -> Vec<(LocalQuad, [u16; 4])> {
        let quad = |x: f32, y: f32, w: f32, h: f32, layer: f32, tex: f32| LocalQuad {
            x,
            y,
            w,
            h,
            uv: [
                x * 0.013 + 0.1,
                0.2 + y * 0.001,
                0.37 + w * 0.01,
                0.4 + h * 0.003,
            ],
            flags: select_flags(layer, tex),
        };
        vec![
            (
                quad(-12.5, 1.0, 5.0, 7.0, 3.0, 1.0),
                pack_color([0.25, 0.5, 1.0, 0.5]),
            ),
            (quad(-7.5, 1.0, 5.0, 7.0, 3.0, 1.0), pack_color([1.0; 4])),
            (
                quad(-1.75, -0.5, 6.0, 8.0, 0.0, 0.0),
                pack_color([0.1, 0.2, 0.3, 1.0]),
            ),
            (
                quad(4.333, 2.0, 1.0, 7.0, 0.0, 0.0),
                pack_color([0.0, 0.0, 0.0, 0.25]),
            ),
            (
                quad(9.1, 9.0, 3.5, 7.25, 2.0, 0.0),
                pack_color([0.9, 0.8, 0.7, 0.6]),
            ),
        ]
    }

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

    /// Eternal: a placed quad, expanded as the vertex shader expands it,
    /// is the four vertices the old `place_quads` wrote, bit for bit.
    #[test]
    fn placed_quads_expand_to_the_old_vertices() {
        let glyphs = glyphs();
        for plane in planes() {
            for flags in [
                light_flags(LightLevels::new(9, 4).lane()),
                light_flags(-1.0) | SHARED_TAG_BIT,
            ] {
                let mut old = Vec::new();
                old_place_quads(&mut old, &plane, &glyphs, flags);
                let (mut quads, mut runs) = storage();
                let mut list = QuadList::new(&mut quads, &mut runs, false);
                place_quads(&mut list, &plane, &glyphs, flags, |&glyph| glyph);
                assert_same(&expanded(list.quads()), &old);
            }
        }
    }

    /// Eternal: streamed quads are the bytes plain stores write.
    #[test]
    fn streamed_quads_are_the_plain_ones() {
        /// One quad's room on its own cache line, as a mapped buffer's.
        #[repr(C, align(64))]
        #[derive(Clone, Copy)]
        #[allow(dead_code)] // Read only as quads.
        struct Line([u8; 64]);

        let glyphs = glyphs();
        let flags = light_flags(LightLevels::new(9, 4).lane()) | SHARED_TAG_BIT;
        for plane in planes() {
            let (mut quads, mut runs) = storage();
            let mut plain = QuadList::new(&mut quads, &mut runs, false);
            place_quads(&mut plain, &plane, &glyphs, flags, |&glyph| glyph);
            let expected = plain.quads().to_vec();
            let expected_runs = plain.runs.clone();

            let mut lines = vec![Line([0xAB; 64]); MAX_WORLD_TEXT_QUADS];
            // SAFETY: a `Line` is a quad's 64 bytes, more aligned; any bytes
            // are a quad.
            let quads: &mut [WorldTextQuad] =
                unsafe { std::slice::from_raw_parts_mut(lines.as_mut_ptr().cast(), lines.len()) };
            let mut stream_runs = Vec::new();
            let mut streamed = QuadList::new(quads, &mut stream_runs, true);
            place_quads(&mut streamed, &plane, &glyphs, flags, |&glyph| glyph);
            store_fence();
            assert_eq!(
                bytemuck::cast_slice::<_, u8>(streamed.quads()),
                bytemuck::cast_slice::<_, u8>(&expected)
            );
            assert_eq!(*streamed.runs, expected_runs);
        }
    }

    /// Eternal: a backdrop's quad expands to the corners it was given, as
    /// the old `push_quad` wrote them.
    #[test]
    fn plain_quads_expand_to_the_old_vertices() {
        let corners = [
            Vec3::new(1.000_1, -2.5, 3.25),
            Vec3::new(1.3, -2.499_9, 3.1),
            Vec3::new(1.299_9, -2.75, -0.0),
            Vec3::new(0.999_9, -2.751, 3.249),
        ];
        let lane = LightLevels::new(15, 2).lane();
        let color = [0.0, 0.0, 0.0, 0.25];
        let mut old = Vec::new();
        old_push_quad(&mut old, corners, [0.0; 4], 0.0, -1.0, color, lane);
        let (mut quads, mut runs) = storage();
        let mut list = QuadList::new(&mut quads, &mut runs, false);
        push_plain_quad(&mut list, corners, color, lane);
        assert_same(&expanded(list.quads()), &old);
    }

    /// Eternal: placing stops where the list is full, as a plain quad does.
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
        let (mut quads, mut runs) = storage();
        let mut list = QuadList::new(&mut quads, &mut runs, false);
        list.len = MAX_WORLD_TEXT_QUADS - 2;
        place_quads(&mut list, &plane, &[quad; 5], 0, |&q| (q, [0; 4]));
        assert_eq!(list.len(), MAX_WORLD_TEXT_QUADS);
        push_plain_quad(&mut list, [Vec3::ZERO; 4], [1.0; 4], -1.0);
        assert_eq!(list.len(), MAX_WORLD_TEXT_QUADS);
    }

    /// Eternal: the runs noted while writing are the old ones, which were
    /// found by reading the vertices back, by quad where those were by
    /// vertex; and cut short as the old ones of a cut list.
    #[test]
    fn runs_are_the_old_ones() {
        let glyphs = glyphs();
        let [plane, other, _] = planes();
        let light = light_flags(LightLevels::new(4, 11).lane());
        let backdrop = [Vec3::X, Vec3::Y, Vec3::Z, Vec3::ONE];
        let mut old = Vec::new();
        let (mut quads, mut runs) = storage();
        let mut list = QuadList::new(&mut quads, &mut runs, false);
        for i in 0..4 {
            let plane = if i % 2 == 0 { plane } else { other };
            old_push_quad(&mut old, backdrop, [0.0; 4], 0.0, -1.0, [0.5; 4], 1.0);
            push_plain_quad(&mut list, backdrop, [0.5; 4], 1.0);
            old_place_quads(&mut old, &plane, &glyphs[i..], light);
            place_quads(&mut list, &plane, &glyphs[i..], light, |&glyph| glyph);
            old_push_quad(&mut old, backdrop, [0.0; 4], 0.0, -1.0, [0.5; 4], 1.0);
            push_plain_quad(&mut list, backdrop, [0.5; 4], 1.0);
        }
        let by_quad = |runs: Vec<TextRun>, offset: u32| -> Vec<TextRun> {
            runs.into_iter()
                .map(|run| TextRun {
                    first: (run.first - offset) / 4,
                    count: run.count / 4,
                    ..run
                })
                .collect()
        };
        assert_eq!(list.quads().len() * 4, old.len());
        drop(list);
        assert!(runs.len() > 4);
        assert_eq!(runs, by_quad(old_text_runs(&old, 0), 0));
        // `prepare` cut the old depth-tested list, then found its runs.
        for len in [0, 1, 2, 3, 7, 12] {
            let mut cut = runs.clone();
            truncate_runs(&mut cut, len);
            let offset = 40;
            let old_cut = old_text_runs(&old[..len as usize * 4], offset);
            assert_eq!(cut, by_quad(old_cut, offset), "cut at {len}");
        }
    }

    /// Eternal: a text placed straight after another on the same font page
    /// carries on its run, and placing nothing leaves the runs alone, as
    /// pushing the quads one at a time noted them.
    #[test]
    fn placing_carries_on_the_last_run() {
        let glyphs = glyphs();
        let [plane, ..] = planes();
        let (mut quads, mut runs) = storage();
        let mut list = QuadList::new(&mut quads, &mut runs, false);
        place_quads(&mut list, &plane, &glyphs[..1], 0, |&glyph| glyph);
        place_quads(&mut list, &plane, &glyphs[..0], 0, |&glyph| glyph);
        place_quads(&mut list, &plane, &glyphs[1..], 0, |&glyph| glyph);
        let placed = list.quads().to_vec();
        drop(list);

        let (mut one_by_one, mut pushed_runs) = storage();
        let mut pushed = QuadList::new(&mut one_by_one, &mut pushed_runs, false);
        for quad in &placed {
            pushed.push(*quad);
        }
        drop(pushed);
        assert_eq!(runs, pushed_runs);
        assert_eq!((runs[0].first, runs[0].count), (0, 2));
    }

    #[test]
    fn quad_is_64_bytes() {
        assert_eq!(std::mem::size_of::<WorldTextQuad>(), 64);
        let attributes = WorldTextQuad::BUFFER.attributes;
        let last = attributes[attributes.len() - 1];
        assert_eq!(last.offset + last.format.size(), 64);
    }
}
