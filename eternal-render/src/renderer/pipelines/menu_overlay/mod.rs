use std::collections::HashMap;
use std::io::{self, Read};
use std::time::{SystemTime, UNIX_EPOCH};

use eternal_text::font::{FontSources, GLYPH_ATLAS_SIZE, GlyphInfo, GlyphMap};
use eternal_text::text::{InlineObject, PREFIX_CODE, TextSpan, font_spans};

use crate::assets::load_resource_image;
use crate::player::default_skin;
use crate::renderer::pipelines::core_gui;
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, packing, rhi, shader, util};
use crate::resources::pack_resources::{POMME_ICON, POMME_ICONS_FONT, POMME_UI_FONT};
use crate::resources::{ResourceError, ResourceId, ResourceManager, resource_id};
use crate::world::block::item_model::ItemHolder;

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
mod mc_text;
#[allow(unused_imports)]
pub use mc_text::*;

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
}

impl VertexSlot {
    fn new(device: &rhi::backend::Device, capacity: usize) -> Self {
        let buffer = rhi::backend::Buffer::new(
            device,
            "menu_vertices",
            (capacity * VERTEX_SIZE) as u64,
            rhi::BufferUsages::VERTEX,
            rhi::MemoryLocation::Host,
        );
        Self {
            buffer,
            capacity,
            retired: Vec::new(),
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
#[derive(Clone, Copy, PartialEq, Eq)]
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
mod tests {
    use super::*;

    /// A tooltip at gui scale 1, where one gui unit is one framebuffer pixel.
    fn unscaled_tooltip(x: f32, y: f32) -> McTooltipDraw {
        McTooltipDraw {
            x,
            y,
            scale: 8.0,
            screen_w: 1000.0,
            screen_h: 1000.0,
            widget: None,
            scrollable: false,
        }
    }

    #[test]
    fn tooltip_box_insets_by_the_padding_and_margin() {
        let layout = tooltip_box(unscaled_tooltip(100.0, 100.0), 1.0, 40.0, 8.0);
        assert_eq!(layout.text_x, 112.0);
        assert_eq!(layout.text_y, 88.0);
        assert_eq!(layout.bg, [100.0, 76.0, 64.0, 32.0]);
    }

    #[test]
    fn tooltip_flips_left_from_the_offset_position() {
        // `DefaultTooltipPositioner`: `x + 12`, then `max(x - 24 - w, 4)`.
        let flipped = tooltip_box(unscaled_tooltip(990.0, 100.0), 1.0, 40.0, 8.0);
        assert_eq!(flipped.text_x, 990.0 + 12.0 - 24.0 - 40.0);
        let clamped = tooltip_box(unscaled_tooltip(990.0, 100.0), 1.0, 995.0, 8.0);
        assert_eq!(clamped.text_x, 4.0);
    }

    #[test]
    fn tooltip_positions_in_whole_gui_units() {
        // At gui scale 3 the 12-unit offset is 36px, from the truncated cursor.
        let draw = McTooltipDraw {
            scale: 24.0,
            ..unscaled_tooltip(100.0, 100.0)
        };
        let layout = tooltip_box(draw, 3.0, 120.0, 24.0);
        assert_eq!((layout.text_x, layout.text_y), (99.0 + 36.0, 99.0 - 36.0));
    }

    #[test]
    fn a_widget_tooltip_sits_below_the_widget() {
        let draw = McTooltipDraw {
            widget: Some((40.0, 20.0)),
            ..unscaled_tooltip(100.0, 50.0)
        };
        let layout = tooltip_box(draw, 1.0, 40.0, 8.0);
        assert_eq!((layout.text_x, layout.text_y), (112.0, 62.0));
    }

    #[test]
    fn a_widget_tooltip_goes_above_a_widget_near_the_bottom() {
        let position = menu_tooltip_position((100, 80), (1000, 100), (40, 8), (70, 20));
        assert_eq!(position, (112, 56));
    }

    #[test]
    fn a_widget_tooltip_flips_left_of_the_cursor_at_the_right_edge() {
        let position = menu_tooltip_position((990, 50), (1000, 1000), (40, 8), (40, 20));
        assert_eq!(position.0, 990 - 12 - 40);
    }

    #[test]
    fn tooltip_lines_after_the_first_drop_two_pixels() {
        let y = |i| tooltip_line_y(88.0, i, 10.0, 1.0);
        assert_eq!([y(0), y(1), y(2)], [88.0, 100.0, 110.0]);
    }

    #[test]
    fn radius_zero_rects_are_hard_premultiplied_quads() {
        let mut verts = Vec::new();
        push_rect(&mut verts, 0.0, 0.0, 10.0, 10.0, 0.0, [1.0, 0.0, 0.0, 0.5]);
        assert_eq!(verts[0].mode, 10.0);
        assert_eq!(verts[0].color, [0.5, 0.0, 0.0, 0.5]);

        let mut rounded = Vec::new();
        push_rect(
            &mut rounded,
            0.0,
            0.0,
            10.0,
            10.0,
            4.0,
            [1.0, 0.0, 0.0, 0.5],
        );
        assert_eq!(rounded[0].mode, 0.0);
        assert_eq!(rounded[0].color, [1.0, 0.0, 0.0, 0.5]);
    }

    #[test]
    fn abutting_effects_merge_into_one_quad() {
        let mut effects = Vec::new();
        add_mc_effect(&mut effects, [0.0, 8.0, 6.0, 9.0], [1.0; 4], None);
        add_mc_effect(&mut effects, [6.0, 8.0, 12.0, 9.0], [1.0; 4], None);
        add_mc_effect(&mut effects, [12.0, 8.0, 18.0, 9.0], [0.5; 4], None);
        assert_eq!(effects.len(), 2);
        assert_eq!(effects[0].rect, [0.0, 8.0, 12.0, 9.0]);
    }

    #[test]
    fn italic_shear_matches_baked_sheet_glyph() {
        // An ASCII glyph spans y 0..8: vanilla shears the top edge by +1 and
        // the bottom by -1.
        let glyph = GlyphInfo {
            atlas_layer: 0,
            colored: false,
            atlas_x: 0,
            atlas_y: 0,
            pixel_w: 5,
            pixel_h: 8,
            draw_w: 5.0,
            draw_h: 8.0,
            left: 0.0,
            top: 0.0,
            advance: 6.0,
            bold_offset: 1.0,
            shadow_offset: 1.0,
        };
        let mut span = TextSpan::new("A".into(), [1.0; 4]);
        span.italic = true;
        let mut verts = Vec::new();
        push_mc_glyph_quads(&mut verts, &glyph, [0.0, 0.0], 1.0, &span, None);
        assert_eq!(verts.len(), 6);
        assert_eq!(verts[0].pos, [1.0, 0.0]);
        assert_eq!(verts[2].pos, [-1.0, 8.0]);
    }

    #[test]
    fn obfuscation_rng_matches_java_random_bounded_sequence() {
        let mut rng = ObfuscationRng::new(0);
        let got: Vec<usize> = (0..10).map(|_| rng.next_int(1000)).collect();
        assert_eq!(got, [360, 948, 29, 447, 515, 53, 491, 761, 719, 854]);

        let mut rng = ObfuscationRng::new(0);
        let got: Vec<usize> = (0..10).map(|_| rng.next_int(16)).collect();
        assert_eq!(got, [11, 13, 3, 9, 10, 4, 8, 1, 9, 12]);
    }

    #[test]
    fn bedrock_nine_slice_reads_the_number_form_only() {
        let dir = std::env::temp_dir().join(format!("pomme-nine-slice-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets/bedrock")).unwrap();
        for (stem, json) in [
            ("number", r#"{ "nineslice_size": 2, "base_size": [4, 4] }"#),
            ("array", r#"{ "nineslice_size": [1, 2, 1, 2] }"#),
        ] {
            std::fs::write(
                dir.join("assets/bedrock").join(format!("{stem}.json")),
                json,
            )
            .unwrap();
        }
        let resources = crate::test_util::test_resources(std::slice::from_ref(&dir));
        assert_eq!(bedrock_nine_slice(&resources, "number"), 2.0);
        assert_eq!(bedrock_nine_slice(&resources, "array"), 0.0);
        assert_eq!(bedrock_nine_slice(&resources, "missing"), 0.0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn downscale_keeps_colour_out_of_the_transparent_border() {
        // Opaque white against the transparent black an anti-aliased sprite
        // sits on; filtering straight alpha would leave the edge texels grey.
        let mut src = image::RgbaImage::new(16, 16);
        for (x, _, px) in src.enumerate_pixels_mut() {
            *px = if x < 8 {
                image::Rgba([255, 255, 255, 255])
            } else {
                image::Rgba([0, 0, 0, 0])
            };
        }

        let out = downscale_straight_alpha(&src, 4, 4);
        assert!(out.pixels().any(|px| px[3] > 0 && px[3] < 255));
        for px in out.pixels().filter(|px| px[3] > 0) {
            assert_eq!([px[0], px[1], px[2]], [255, 255, 255], "alpha {}", px[3]);
        }
    }
}
