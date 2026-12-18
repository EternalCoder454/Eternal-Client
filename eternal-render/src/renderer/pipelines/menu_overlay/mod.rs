use std::collections::HashMap;
use std::io::{self, Read};
use std::time::{SystemTime, UNIX_EPOCH};

use eternal_game::player::default_skin;
use eternal_game::world::block::item_model::ItemHolder;
use eternal_resources::assets::load_resource_image;
use eternal_resources::pack_resources::{POMME_ICON, POMME_ICONS_FONT, POMME_UI_FONT};
use eternal_resources::{ResourceError, ResourceId, ResourceManager, resource_id};
use eternal_text::font::{FontSources, GLYPH_ATLAS_SIZE, GlyphInfo, GlyphMap};
use eternal_text::text::{InlineObject, PREFIX_CODE, TextSpan, font_spans};

use crate::renderer::pipelines::core_gui;
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, packing, rhi, shader, util};

mod font_atlas;
#[allow(unused_imports)]
pub use font_atlas::*;
mod geometry;
#[allow(unused_imports)]
pub use geometry::*;
mod pipeline;
#[allow(unused_imports)]
pub use pipeline::*;
mod elements;
#[allow(unused_imports)]
pub use elements::*;
mod sprites;
#[allow(unused_imports)]
pub use sprites::*;
mod sprite_atlas;
#[allow(unused_imports)]
pub use sprite_atlas::*;
mod textures;
#[allow(unused_imports)]
pub use textures::*;
mod draw;
#[allow(unused_imports)]
pub use draw::*;
mod dynamic_atlas;
#[allow(unused_imports)]
pub use dynamic_atlas::*;
mod mc_text;
#[allow(unused_imports)]
pub use mc_text::*;
mod mesh_cache;
#[allow(unused_imports)]
pub use mesh_cache::*;

const ATLAS_SIZE: u32 = 512;
const RASTER_PX: f32 = 48.0;
const UNDERWATER_TEXTURE: ResourceId = resource_id!("minecraft:textures/misc/underwater.png");
/// Pages the glyph atlas arrays start with, 1 MiB per array: enough for Latin,
/// obfuscated and a few thousand CJK glyphs without growing.
const INITIAL_GRAYSCALE_FONT_LAYERS: u32 = 16;
const INITIAL_COLORED_FONT_LAYERS: u32 = 4;

/// menu_overlay.frag's texture slots: slot `n` binds its texture at `n` and
/// its sampler at `TEXTURE_SLOTS + n`.
const TEXTURE_SLOTS: u32 = 9;
const TEXTURES: &[rhi::BindGroupLayoutEntry] = &{
    let stage = rhi::ShaderStages::FRAGMENT;
    let mut entries = [rhi::BindGroupLayoutEntry::texture(stage); 2 * TEXTURE_SLOTS as usize];
    let mut i = TEXTURE_SLOTS as usize;
    while i < entries.len() {
        entries[i] = rhi::BindGroupLayoutEntry::sampler(stage);
        i += 1;
    }
    entries
};

/// The bindings pointing texture slot `slot` at `texture`, sampled with
/// `sampler`.
fn slot_bindings(
    slot: u32,
    texture: rhi::backend::TextureHandle,
    sampler: rhi::backend::Sampler,
) -> [(u32, rhi::backend::BindingResource); 2] {
    [
        (slot, rhi::backend::BindingResource::Texture(texture)),
        (
            TEXTURE_SLOTS + slot,
            rhi::backend::BindingResource::Sampler(sampler),
        ),
    ]
}

/// Each [`TEXTURES`] slot's texture and sampler.
type TextureSlots = [(rhi::backend::TextureHandle, rhi::backend::Sampler); TEXTURE_SLOTS as usize];

/// The [`TEXTURES`] bindings pointing every slot at its texture.
fn texture_slot_bindings(slots: &TextureSlots) -> Vec<(u32, rhi::backend::BindingResource)> {
    (0..)
        .zip(slots)
        .flat_map(|(slot, &(texture, sampler))| slot_bindings(slot, texture, sampler))
        .collect()
}

pub const ICON_USER: char = '\u{f007}';
pub const ICON_LINK: char = '\u{f0c1}';
pub const ICON_PAINTBRUSH: char = '\u{f1fc}';
pub const ICON_GEAR: char = '\u{f013}';
pub const ICON_GLOBE: char = '\u{f0ac}';
pub const ICON_COMMENT: char = '\u{f075}';
pub const ICON_CODE: char = '\u{f121}';
pub const ICON_CHECK: char = '\u{f00c}';
pub const ICON_USERS: char = '\u{f0c0}';
pub const ICON_LANGUAGE: char = '\u{f1ab}';
pub const ICON_UNIVERSAL_ACCESS: char = '\u{f29a}';
pub const ICON_DOWNLOAD: char = '\u{f019}';
pub const ICON_RETRY: char = '\u{f2f9}';
/// Eternal: the Friends screen's Join and Invite (`friends::sharing`).
pub const ICON_PLAY: char = '\u{f04b}';
pub const ICON_ENVELOPE: char = '\u{f0e0}';

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
    mode: f32,
    rect_size: [f32; 2],
    corner_radius: f32,
}

const INITIAL_VERTICES: usize = 16384;
const VERTEX_SIZE: usize = size_of::<Vertex>();

/// One frame slot's vertex buffer. It grows by replacing the buffer; the old
/// one may still be read by draws recorded earlier, so it is only freed once
/// the slot comes round again.
struct VertexSlot {
    buffer: rhi::backend::Buffer,
    capacity: usize,
    retired: Vec<rhi::backend::Buffer>,
    /// Eternal: the cached meshes `buffer` holds, as (first vertex, vertex
    /// count, [`MenuMesh::id`]), so drawing one again skips the copy.
    held: Vec<(u32, u32, u64)>,
}

impl VertexSlot {
    fn new(device: &rhi::backend::Device, capacity: usize) -> Self {
        let buffer = rhi::backend::Buffer::new(
            device,
            "menu_vertices",
            (capacity * VERTEX_SIZE) as u64,
            rhi::BufferUsages::VERTEX,
            // Eternal: cached system memory, as entity instances use: the
            // whole HUD is rewritten every frame, and the copy straight into
            // video memory was 2.5% of a lobby frame.
            crate::renderer::pipelines::entity_renderer::stream_location(),
        );
        Self {
            buffer,
            capacity,
            retired: Vec::new(),
            held: Vec::new(),
        }
    }

    /// Eternal: writes `vertices` from `base` unless the buffer already holds
    /// that cached mesh there. A slot is written only after its fence, so
    /// the bytes left from its last frame are still in place.
    fn write(&mut self, base: u32, vertices: &[Vertex], id: u64) {
        let count = vertices.len() as u32;
        if id != 0 && self.held.contains(&(base, count, id)) {
            return;
        }
        self.buffer
            .write_at(base as usize * VERTEX_SIZE, bytemuck::cast_slice(vertices));
        let end = base + count;
        self.held
            .retain(|&(start, len, _)| start + len <= base || end <= start);
        if id != 0 {
            self.held.push((base, count, id));
        }
    }

    fn free_retired(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.retired);
    }

    fn destroy(mut self, device: &rhi::backend::Device) {
        self.free_retired(device);
        self.buffer.destroy(device);
    }
}

/// One frame slot's host buffer for glyph uploads. Unlike [`VertexSlot`] it
/// frees a replaced buffer at once: the slot's fence has passed, and a frame
/// uploads glyphs only once.
#[derive(Default)]
struct GlyphStaging {
    buffer: Option<rhi::backend::Buffer>,
}

impl GlyphStaging {
    /// Copies `bytes` to the start of the buffer, growing it to fit.
    fn fill(
        &mut self,
        device: &rhi::backend::Device,
        bytes: &[u8],
    ) -> Result<rhi::backend::BufferHandle, String> {
        let size = bytes.len() as u64;
        let buffer = match &mut self.buffer {
            Some(buffer) if buffer.size() >= size => buffer,
            slot => {
                let grown = rhi::backend::Buffer::try_new(
                    device,
                    "mc_font_staging",
                    size.next_power_of_two(),
                    rhi::BufferUsages::COPY_SRC,
                    rhi::MemoryLocation::Host,
                )?;
                if let Some(old) = slot.take() {
                    old.destroy(device);
                }
                slot.insert(grown)
            }
        };
        buffer.write(bytes);
        Ok(buffer.handle())
    }

    fn destroy(self, device: &rhi::backend::Device) {
        if let Some(buffer) = self.buffer {
            buffer.destroy(device);
        }
    }
}

/// The blend a batch draws with, each its own pipeline over the same
/// shaders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlayBlend {
    Over,
    /// Vanilla `RenderPipelines.CROSSHAIR`.
    Invert,
    /// Vanilla `RenderPipelines.VIGNETTE`.
    Vignette,
}

impl OverlayBlend {
    const ALL: [Self; 3] = [Self::Over, Self::Invert, Self::Vignette];

    fn of(elem: &MenuElement) -> Self {
        match elem {
            MenuElement::ImageInvert { .. } => Self::Invert,
            MenuElement::Vignette { .. } | MenuElement::CreditsVignette { .. } => Self::Vignette,
            _ => Self::Over,
        }
    }

    fn state(self) -> rhi::BlendState {
        match self {
            Self::Over => rhi::BlendState::TRANSLUCENT_PREMULTIPLIED_ALPHA,
            // Transparent texels output rgb 0 / alpha 0, so the blend's
            // ONE_MINUS_SRC_COLOR keeps dst.
            Self::Invert => rhi::BlendState::INVERT,
            Self::Vignette => rhi::BlendState::VIGNETTE,
        }
    }
}

#[derive(Debug, PartialEq)]
struct DrawOp {
    start: u32,
    count: u32,
    scissor: Option<[f32; 4]>,
    blend: OverlayBlend,
}

/// Ends the current batch (if non-empty) as a `DrawOp` and starts the next
/// one at `end`.
fn flush_draw_op(
    draw_ops: &mut Vec<DrawOp>,
    cmd_start: &mut u32,
    end: u32,
    scissor: Option<[f32; 4]>,
    blend: OverlayBlend,
) {
    if end > *cmd_start {
        draw_ops.push(DrawOp {
            start: *cmd_start,
            count: end - *cmd_start,
            scissor,
            blend,
        });
    }
    *cmd_start = end;
}

/// A run of overlay quads `vertices` (six per quad: top left, top right,
/// bottom left, top right, bottom right, bottom left) as vanilla's (four:
/// top left, bottom left, bottom right, top right) in GUI units, with
/// straight colours. A glyph's position is its corner before pixel rounding.
fn core_quad_vertices(
    draw: core_gui::CoreDraw,
    vertices: &[Vertex],
    scale: f32,
    out: &mut Vec<core_gui::CoreVertex>,
) {
    for quad in vertices.chunks_exact(6) {
        for &i in &[0, 2, 4, 1] {
            let v = &quad[i];
            let (pos, color) = match draw {
                core_gui::CoreDraw::Text { .. } => ([v.rect_size[1], v.corner_radius], v.color),
                core_gui::CoreDraw::Fill => {
                    let [r, g, b, a] = v.color;
                    let straight = if a > 0.0 {
                        [r / a, g / a, b / a, a]
                    } else {
                        [0.0; 4]
                    };
                    (v.pos, straight)
                }
                core_gui::CoreDraw::Sprite { .. } => (v.pos, v.color),
            };
            out.push(core_gui::CoreVertex {
                pos: [pos[0] / scale, pos[1] / scale, 0.0],
                color,
                uv: v.uv,
            });
        }
    }
}

const VERTEX_BUFFERS: [rhi::VertexBufferLayout<'static>; 1] = [rhi::vertex_buffer!(
    Vertex,
    [Float32x2, Float32x2, Float32x4, Float32, Float32x2, Float32]
)];

/// The overlay pipeline for each [`OverlayBlend`], in its order.
fn create_pipelines(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> [rhi::backend::RenderPipeline; 3] {
    OverlayBlend::ALL.map(|blend| {
        let desc = rhi::RenderPipelineDesc {
            blend: Some(blend.state()),
            ..rhi::RenderPipelineDesc::new(
                "menu overlay",
                shader::include_shader!("menu_overlay.vert"),
                shader::include_shader!("menu_overlay.frag"),
                &VERTEX_BUFFERS,
            )
        };
        rhi::backend::create_render_pipeline(device, targets, layout, &desc)
    })
}

#[cfg(test)]
mod tests;
