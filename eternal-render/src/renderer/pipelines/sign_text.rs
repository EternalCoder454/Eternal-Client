//! Sign text: vanilla `AbstractSignRenderer.submitSignText` with
//! `StandingSignRenderer`'s and `HangingSignRenderer`'s text transforms.

use eternal_game::world::block_entity::{SignBlock, SignText};
use eternal_terrain::chunk::block_lighter::LightLevels;
use eternal_text::font::GlyphMap;
use eternal_text::text::{TextSpan, font_spans, format_component_spans, rgb};
use eternal_world::position::BlockPos;
use glam::{DVec3, Mat4, Vec3};

use crate::renderer::pipelines::world_text::{
    MAX_WORLD_TEXT_VERTS, WorldTextVertices, push_spans, spans_advance, spans_width,
};

/// A sign to draw (vanilla `SignRenderState`).
pub struct SignRenderInfo {
    pub pos: BlockPos,
    pub block: SignBlock,
    pub light: LightLevels,
    /// Front, then back; shared, so a frame hands over the copy the last
    /// one did until the sign changes.
    pub faces: std::sync::Arc<[SignFace; 2]>,
}

/// One face's text, styled over its ink colour.
pub struct SignFace {
    lines: [Vec<TextSpan>; 4],
    glowing: bool,
    /// The dark colour drawn around glowing text, when shown.
    outline: Option<[f32; 4]>,
}

impl SignFace {
    /// `outline_visible` is `AbstractSignRenderer.isOutlineVisible`.
    pub fn new(text: &SignText, outline_visible: bool) -> Self {
        let ink = rgb(text.ink_color());
        Self {
            lines: std::array::from_fn(|i| format_component_spans(&text.messages[i], ink)),
            glowing: text.has_glowing_text,
            outline: (text.has_glowing_text && (text.is_black() || outline_visible))
                .then(|| rgb(text.dark_color())),
        }
    }
}

/// The eight one-pixel offsets `Font`'s outline mode draws behind the text.
const OUTLINE_OFFSETS: [(f32, f32); 8] = [
    (-1.0, -1.0),
    (0.0, -1.0),
    (1.0, -1.0),
    (-1.0, 0.0),
    (1.0, 0.0),
    (-1.0, 1.0),
    (0.0, 1.0),
    (1.0, 1.0),
];

/// Eternal: each sign face's lines as last laid out, kept between frames.
/// Wrapping and measuring every line of every sign each frame cost more
/// than drawing them; a face's text rarely changes, and when it does (or
/// its block does) its lines are laid out again.
#[derive(Default)]
pub struct SignLayouts {
    faces: std::collections::HashMap<(BlockPos, bool), FaceLayout>,
}

struct FaceLayout {
    /// What these were laid out from: when it's the same shared copy, the
    /// lines needn't be compared.
    block: SignBlock,
    source: std::sync::Arc<[SignFace; 2]>,
    lines: [Vec<TextSpan>; 4],
    /// Each line as drawn: cut to the sign's width, and its start x.
    shown: [(Vec<TextSpan>, f32); 4],
    seen: bool,
}

impl FaceLayout {
    fn new(
        block: SignBlock,
        source: &std::sync::Arc<[SignFace; 2]>,
        lines: &[Vec<TextSpan>; 4],
        glyph_map: &GlyphMap,
    ) -> Self {
        let shown = std::array::from_fn(|i| {
            let line = font_spans(&lines[i]);
            let width = |spans: &[TextSpan]| spans_advance(spans, glyph_map);
            let shown = eternal_text::text::wrap_spans(&line, block.max_text_line_width(), &width)
                .swap_remove(0);
            let x1 = -((spans_width(&shown, glyph_map) as i32 / 2) as f32);
            (shown, x1)
        });
        Self {
            block,
            source: source.clone(),
            lines: lines.clone(),
            shown,
            seen: true,
        }
    }
}

pub fn push_signs(
    verts: &mut WorldTextVertices,
    layouts: &mut SignLayouts,
    anchor: DVec3,
    camera: DVec3,
    glyph_map: &GlyphMap,
    signs: &[SignRenderInfo],
) {
    let verts = &mut verts.depth_tested;
    for layout in layouts.faces.values_mut() {
        layout.seen = false;
    }
    push_sign_faces(verts, layouts, anchor, camera, glyph_map, signs);
    layouts.faces.retain(|_, layout| layout.seen);
}

fn push_sign_faces(
    verts: &mut Vec<crate::renderer::pipelines::world_text::WorldTextVertex>,
    layouts: &mut SignLayouts,
    anchor: DVec3,
    camera: DVec3,
    glyph_map: &GlyphMap,
    signs: &[SignRenderInfo],
) {
    let cull = crate::renderer::cull_options::sign_text();
    for sign in signs {
        let origin = Mat4::from_translation((sign.pos.corner() - anchor).as_vec3());
        let block = sign.block;
        let line_height = block.text_line_height();
        let midpoint = 4.0 * line_height / 2.0;
        for (face, front) in sign.faces.iter().zip([true, false]) {
            let m = origin * text_transformation(block, front);
            // Eternal: text only shows from the side it faces, the board
            // hiding it from the other; keep its layout for when it turns.
            if cull && !text_faces(&m, anchor, camera) {
                if let Some(layout) = layouts.faces.get_mut(&(sign.pos, front)) {
                    layout.seen = true;
                }
                continue;
            }
            let light = if face.glowing {
                LightLevels::FULL_BRIGHT
            } else {
                sign.light
            }
            .lane();
            let layout = layouts
                .faces
                .entry((sign.pos, front))
                .and_modify(|layout| {
                    if layout.block != block {
                        *layout = FaceLayout::new(block, &sign.faces, &face.lines, glyph_map);
                    } else if !std::sync::Arc::ptr_eq(&layout.source, &sign.faces) {
                        if layout.lines == face.lines {
                            layout.source = sign.faces.clone();
                        } else {
                            *layout = FaceLayout::new(block, &sign.faces, &face.lines, glyph_map);
                        }
                    }
                    layout.seen = true;
                })
                .or_insert_with(|| FaceLayout::new(block, &sign.faces, &face.lines, glyph_map));
            for (i, (shown, x1)) in layout.shown.iter().enumerate() {
                if verts.len() + 128 > MAX_WORLD_TEXT_VERTS {
                    return;
                }
                let (shown, x1) = (shown, *x1);
                let y = i as f32 * line_height - midpoint;
                // The outline copies first, then the text over them.
                let outline = face
                    .outline
                    .into_iter()
                    .flat_map(|color| OUTLINE_OFFSETS.map(|offset| (offset, Some(color))));
                for ((dx, dy), color) in outline.chain([((0.0, 0.0), None)]) {
                    let at =
                        |x: f32, ty: f32| m.transform_point3(Vec3::new(x + dx, y + ty + dy, 0.0));
                    let color = |span: &TextSpan| color.unwrap_or(span.color);
                    push_spans(verts, glyph_map, shown, x1, &at, &color, light, false);
                }
            }
        }
    }
}

/// Eternal: whether the camera is in front of the text plane `m` places
/// (block-local to anchor-relative), a sliver of 5 cm behind it included so
/// a camera at the board's face still sees the text.
fn text_faces(m: &Mat4, anchor: DVec3, camera: DVec3) -> bool {
    let point = anchor + m.transform_point3(Vec3::ZERO).as_dvec3();
    let normal = m.transform_vector3(Vec3::Z).normalize_or_zero().as_dvec3();
    in_front_of(camera, point, normal, -0.05)
}

/// `StandingSignRenderer.textTransformation` and
/// `HangingSignRenderer.textTransformation`, block-local.
fn text_transformation(block: SignBlock, front: bool) -> Mat4 {
    let flip = if front {
        Mat4::IDENTITY
    } else {
        Mat4::from_rotation_y(180f32.to_radians())
    };
    let (offset, scale) = if block.hanging {
        (Vec3::new(0.0, -0.32, 0.073), 0.0140625)
    } else {
        (Vec3::new(0.0, 0.33333334, 0.046666667), 0.010416667)
    };
    block.base_transformation()
        * flip
        * Mat4::from_translation(offset)
        * Mat4::from_scale(Vec3::new(scale, -scale, scale))
}

/// Whether a camera at `camera` is in front of the plane through `point`
/// facing `normal`, by more than `margin` blocks.
pub fn in_front_of(camera: DVec3, point: DVec3, normal: DVec3, margin: f64) -> bool {
    (camera - point).dot(normal) > margin
}
