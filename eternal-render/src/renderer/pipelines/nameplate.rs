use eternal_terrain::chunk::block_lighter::LightLevels;
use eternal_text::font::{GlyphInfo, GlyphMap};
use eternal_text::text::{TextSpan, font_spans};
use glam::DVec3;

use crate::renderer::pipelines::world_text::{
    MAX_WORLD_TEXT_VERTS, SHARED_TAG_BIT, WorldTextVertices, push_quad,
};

pub const NAME_TAG_SCALE: f32 = 0.025;

/// A name tag to draw: vanilla `SubmitNodeCollection.submitNameTag`.
#[derive(Clone, Debug)]
pub struct NameplateRenderInfo {
    /// Its anchor, the middle of the text's top edge.
    pub position: DVec3,
    pub spans: Vec<TextSpan>,
    /// A sneaking entity's tag, drawn faint and only where not hidden.
    pub discrete: bool,
    /// The entity's light (`getPackedLightCoords`).
    pub light: LightLevels,
}

/// A see-through tag's dimmed copy with its backdrop, drawn over terrain,
/// then the depth-tested text.
pub fn push_nameplates(
    verts: &mut WorldTextVertices,
    camera: &crate::renderer::camera::Camera,
    camera_render_pos: DVec3,
    anchor: DVec3,
    glyph_map: &GlyphMap,
    nameplates: &[NameplateRenderInfo],
    share_text: bool,
) {
    let (right, up) = camera.billboard_axes();
    let forward = camera.forward();
    let away = forward * 0.002;

    // Eternal: each glyph is looked up once and its quad placed once, then
    // written for both of a tag's passes, where `spans_width` and two
    // `push_spans` looked every glyph up three times and placed it twice.
    // The arithmetic is theirs, so the vertices are the same.
    let mut glyphs: Vec<(usize, GlyphInfo)> = Vec::new();
    let mut quads: Vec<GlyphQuad> = Vec::new();
    for plate in nameplates {
        if verts.len() + 128 > MAX_WORLD_TEXT_VERTS {
            break;
        }
        let to_cam = (camera_render_pos - plate.position).as_vec3();
        if to_cam.dot(forward) >= 0.0 {
            continue;
        }

        let spans = font_spans(&plate.spans);
        // `spans_width`: the unrounded advance, rounded up.
        glyphs.clear();
        let mut advance = 0.0f32;
        for (si, span) in spans.iter().enumerate() {
            let font_set = glyph_map.font_set(span.font.as_deref());
            for ch in span.text.chars() {
                let gi = glyph_map.glyph_in(font_set, ch);
                advance += gi.advance;
                if span.bold {
                    advance += gi.bold_offset;
                }
                glyphs.push((si, gi));
            }
        }
        let text_w = advance.ceil();
        if text_w <= 0.0 {
            continue;
        }
        let start_x = -text_w / 2.0;
        let center = (plate.position - anchor).as_vec3();
        // Text-space (x right, y down) to world space.
        let at = |x: f32, y: f32| center + (right * x - up * y) * NAME_TAG_SCALE;

        let light = plate.light.lane();
        // `LightCoordsUtil.lightCoordsWithEmission(light, 2)`.
        let emissive = LightLevels::new(plate.light.sky(), plate.light.block().max(2)).lane();

        // `Font`'s background: one pixel around the text, a line high.
        let push_bg = |verts: &mut Vec<_>, alpha: f32| {
            let corners = [
                at(start_x - 1.0, -1.0) + away,
                at(start_x + text_w + 1.0, -1.0) + away,
                at(start_x + text_w + 1.0, 9.0) + away,
                at(start_x - 1.0, 9.0) + away,
            ];
            push_quad(
                verts,
                corners,
                [0.0; 4],
                0.0,
                -1.0,
                [0.0, 0.0, 0.0, alpha],
                light,
            );
        };

        // `push_spans`' layout, without a shadow.
        quads.clear();
        let mut cur_x = start_x;
        for &(si, gi) in &glyphs {
            let bold = spans[si].bold;
            if gi.pixel_w > 0 && gi.pixel_h > 0 {
                let offsets: &[f32] = if bold { &[0.0, gi.bold_offset] } else { &[0.0] };
                let uv = gi.uv_bounds();
                let tex = if gi.colored { 1.0 } else { 0.0 };
                let shift = 0.0;
                for &offset in offsets {
                    let x = cur_x + gi.left + offset + shift;
                    let y = gi.top + shift;
                    quads.push(GlyphQuad {
                        span: si,
                        corners: [
                            at(x, y),
                            at(x + gi.draw_w, y),
                            at(x + gi.draw_w, y + gi.draw_h),
                            at(x, y + gi.draw_h),
                        ],
                        uv,
                        layer: gi.atlas_layer as f32,
                        tex,
                    });
                }
            }
            cur_x += gi.advance;
            if bold {
                cur_x += gi.bold_offset;
            }
        }
        let push_text = |verts: &mut Vec<_>, alpha: f32, light: f32| {
            for quad in &quads {
                let mut color = spans[quad.span].color;
                color[3] *= alpha;
                push_quad(
                    verts,
                    quad.corners,
                    quad.uv,
                    quad.layer,
                    quad.tex,
                    color,
                    light,
                );
            }
        };

        // `SubmitNodeCollection.submitNameTag` at the default text
        // background opacity, 0.25, so text alpha 0.5.
        // TODO: the Text Background option, once Pomme has it.
        if plate.discrete {
            push_bg(&mut verts.depth_tested, 0.25);
            push_text(&mut verts.depth_tested, 0.5, light);
        } else if share_text {
            // Eternal: the text once, as the depth-tested pass draws it; the
            // see-through pass halves its alpha and has no light to differ.
            // Half the vertices a tag wrote, every frame.
            push_bg(&mut verts.see_through, 0.25);
            let start = verts.shared.len();
            push_text(&mut verts.shared, 1.0, emissive);
            for vertex in &mut verts.shared[start..] {
                vertex.flags |= SHARED_TAG_BIT;
            }
        } else {
            push_bg(&mut verts.see_through, 0.25);
            push_text(&mut verts.see_through, 0.5, light);
            push_text(&mut verts.depth_tested, 1.0, emissive);
        }
    }
}

/// One glyph's quad, placed once for both of a tag's passes.
struct GlyphQuad {
    span: usize,
    corners: [glam::Vec3; 4],
    uv: [f32; 4],
    layer: f32,
    tex: f32,
}
