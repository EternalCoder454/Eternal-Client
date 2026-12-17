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
    pub spans: std::sync::Arc<[TextSpan]>,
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

    // Eternal: a tag's glyphs are laid out once in text space while its
    // text stays the same (the game hands the same shared text each frame
    // until it changes), then only placed in the world each frame. The
    // arithmetic is the one `push_spans` uses, so the vertices are the same.
    let mut quads: Vec<GlyphQuad> = Vec::new();
    LAYOUTS.with_borrow_mut(|layouts| {
        layouts.begin(glyph_map.id);
        for plate in nameplates {
            if verts.len() + 128 > MAX_WORLD_TEXT_VERTS {
                break;
            }
            let to_cam = (camera_render_pos - plate.position).as_vec3();
            if to_cam.dot(forward) >= 0.0 {
                continue;
            }

            let layout = layouts.get(&plate.spans, glyph_map);
            let text_w = layout.text_w;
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

            quads.clear();
            for glyph in &layout.glyphs {
                let (x, y) = (start_x + glyph.x, glyph.y);
                quads.push(GlyphQuad {
                    color: glyph.color,
                    corners: [
                        at(x, y),
                        at(x + glyph.w, y),
                        at(x + glyph.w, y + glyph.h),
                        at(x, y + glyph.h),
                    ],
                    uv: glyph.uv,
                    layer: glyph.layer,
                    tex: glyph.tex,
                });
            }
            let push_text = |verts: &mut Vec<_>, alpha: f32, light: f32| {
                for quad in &quads {
                    let mut color = quad.color;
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
                // Eternal: the text once, as the depth-tested pass draws it;
                // the see-through pass halves its alpha and has no light to
                // differ. Half the vertices a tag wrote, every frame.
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
    });
}

/// One glyph's quad, placed once for both of a tag's passes.
struct GlyphQuad {
    color: [f32; 4],
    corners: [glam::Vec3; 4],
    uv: [f32; 4],
    layer: f32,
    tex: f32,
}

/// Eternal: one glyph of a tag laid out in text space (x from the text's
/// left edge, y down), with its span's colour.
struct LaidGlyph {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    uv: [f32; 4],
    layer: f32,
    tex: f32,
    color: [f32; 4],
}

struct Layout {
    text_w: f32,
    glyphs: Vec<LaidGlyph>,
}

/// Eternal: tag layouts by their text's address, each holding its text so
/// the address can't be reused while cached; one unused a few hundred
/// frames is dropped, and all of them when fonts reload.
#[derive(Default)]
struct Layouts {
    map: foldhash::HashMap<usize, (std::sync::Arc<[TextSpan]>, Layout, u32)>,
    frame: u32,
    glyph_map: u64,
}

thread_local! {
    static LAYOUTS: std::cell::RefCell<Layouts> = Default::default();
}

impl Layouts {
    fn begin(&mut self, glyph_map: u64) {
        self.frame = self.frame.wrapping_add(1);
        if self.glyph_map != glyph_map {
            self.glyph_map = glyph_map;
            self.map.clear();
        }
        if self.frame % 256 == 0 {
            let frame = self.frame;
            self.map
                .retain(|_, (_, _, seen)| frame.wrapping_sub(*seen) < 512);
        }
    }

    fn get(&mut self, text: &std::sync::Arc<[TextSpan]>, glyph_map: &GlyphMap) -> &Layout {
        let frame = self.frame;
        let key = std::sync::Arc::as_ptr(text) as *const TextSpan as usize;
        let entry = self
            .map
            .entry(key)
            .or_insert_with(|| (text.clone(), lay_out(text, glyph_map), frame));
        entry.2 = frame;
        &entry.1
    }
}

/// `spans_width` and `push_spans`' layout, without a shadow.
fn lay_out(text: &[TextSpan], glyph_map: &GlyphMap) -> Layout {
    let spans = font_spans(text);
    let mut glyphs: Vec<(usize, GlyphInfo)> = Vec::new();
    // `spans_width`: the unrounded advance, rounded up.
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
    let mut laid = Vec::new();
    let mut cur_x = 0.0f32;
    for &(si, gi) in &glyphs {
        let bold = spans[si].bold;
        if gi.pixel_w > 0 && gi.pixel_h > 0 {
            let offsets: &[f32] = if bold { &[0.0, gi.bold_offset] } else { &[0.0] };
            for &offset in offsets {
                laid.push(LaidGlyph {
                    x: cur_x + gi.left + offset,
                    y: gi.top,
                    w: gi.draw_w,
                    h: gi.draw_h,
                    uv: gi.uv_bounds(),
                    layer: gi.atlas_layer as f32,
                    tex: if gi.colored { 1.0 } else { 0.0 },
                    color: spans[si].color,
                });
            }
        }
        cur_x += gi.advance;
        if bold {
            cur_x += gi.bold_offset;
        }
    }
    Layout {
        text_w,
        glyphs: laid,
    }
}
