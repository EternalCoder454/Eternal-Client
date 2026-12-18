//! Text displays: vanilla `DisplayRenderer.TextDisplayRenderer.submitInner`,
//! the text wrapped to its line width, centred over its background.

use eternal_game::entity::display::Align;
use eternal_terrain::chunk::block_lighter::LightLevels;
use eternal_text::font::GlyphMap;
use eternal_text::text::{TextSpan, font_spans};
use glam::{Mat4, Vec3};

use crate::renderer::pipelines::world_text::{
    LocalQuad, TextPlane, WorldTextVertices, light_flags, pack_channel, place_quads, push_quad,
    spans_advance, spans_width,
};

/// `Font.lineHeight` plus `submitInner`'s one-pixel line spacing.
const LINE_HEIGHT: f32 = 10.0;

/// `Font.SHADOW_DEPTH`: the text sits this far over its shadow.
const SHADOW_DEPTH: f32 = 0.03;

/// `Font.prepareBackground`'s depth, behind the text.
const BACKGROUND_DEPTH: f32 = -0.01;

/// A text display to draw.
#[derive(Clone, Debug)]
pub struct TextDisplayRenderInfo {
    /// The display's pose, anchor-relative, up to `submitInner`.
    pub pose: Mat4,
    pub spans: std::sync::Arc<[TextSpan]>,
    pub line_width: f32,
    pub align: Align,
    pub shadow: bool,
    pub see_through: bool,
    /// `textOpacity`, as the text's alpha.
    pub opacity: u8,
    /// ARGB, 0 for none.
    pub background: u32,
    pub light: LightLevels,
}

type Measure<'a> = &'a dyn Fn(&[TextSpan]) -> f32;

/// `TextDisplayRenderer.splitLines`: the text wrapped to `line_width`, each
/// line with its width, and the widest; empty text has no lines.
fn split_lines(
    spans: &[TextSpan],
    line_width: f32,
    advance: Measure<'_>,
    width: Measure<'_>,
) -> (Vec<(Vec<TextSpan>, f32)>, f32) {
    if spans.iter().all(|span| span.text.is_empty()) {
        return (Vec::new(), 0.0);
    }
    let lines: Vec<_> = eternal_text::text::wrap_spans(spans, line_width, advance)
        .into_iter()
        .map(|line| {
            let w = width(&line);
            (line, w)
        })
        .collect();
    let widest = lines.iter().map(|(_, w)| *w).fold(0.0, f32::max);
    (lines, widest)
}

/// The displays' text and backgrounds; `camera` is anchor-relative.
// TODO: the depth-tested pass lacks `TEXT_POLYGON_OFFSET`'s depth write and
// bias, and the distance sort of translucent submits.
pub fn push_text_displays(
    verts: &mut WorldTextVertices,
    camera: Vec3,
    glyph_map: &GlyphMap,
    displays: &[TextDisplayRenderInfo],
) {
    let advance = |spans: &[TextSpan]| spans_advance(spans, glyph_map);
    let measure = |spans: &[TextSpan]| spans_width(spans, glyph_map);
    // Eternal: vanilla's `TextDisplay.cacheDisplay`: the split lines are
    // kept per text, line width and alignment, here with their glyphs laid
    // out, and done again only when one changes or fonts reload; a frame
    // only places them by the display's pose. Splitting every frame was
    // 15% of a Minehut lobby frame, placing glyph by glyph 9% of Minekeep's.
    SPLITS.with_borrow_mut(|splits| {
        splits.begin(glyph_map.id);
        for display in displays {
            let layout = splits.get(&display.spans, display.line_width, display.align, || {
                let spans = font_spans(&display.spans);
                let (lines, width) = split_lines(&spans, display.line_width, &advance, &measure);
                lay_out(&lines, width, display.align, glyph_map)
            });
            let (width, height) = (layout.width, layout.height);
            let pose = display.pose
                * Mat4::from_rotation_y(std::f32::consts::PI)
                * Mat4::from_scale(Vec3::splat(-0.025))
                * Mat4::from_translation(Vec3::new(1.0 - width / 2.0, -height, 0.0));
            // The text render types cull back faces, by the winding of the
            // plane its x and y axes span.
            let (axis_x, axis_y, axis_z) = (
                pose.transform_vector3(Vec3::X),
                pose.transform_vector3(Vec3::Y),
                pose.transform_vector3(Vec3::Z),
            );
            let origin = pose.transform_point3(Vec3::ZERO);
            if axis_y.cross(axis_x).dot(camera - origin) <= 0.0 {
                continue;
            }
            // The pose is affine, so a point is its origin plus its axes
            // scaled.
            let at = |z: f32| {
                let base = origin + axis_z * z;
                move |x: f32, y: f32| base + axis_x * x + axis_y * y
            };
            let list = if display.see_through {
                &mut verts.see_through
            } else {
                &mut verts.depth_tested
            };
            let light = display.light.lane();
            if display.background != 0 {
                let argb = display.background;
                let channel = |shift: u32| ((argb >> shift) & 0xFF) as f32 / 255.0;
                let corner = at(BACKGROUND_DEPTH);
                push_quad(
                    list,
                    [
                        corner(-1.0, -1.0),
                        corner(width, -1.0),
                        corner(width, height),
                        corner(-1.0, height),
                    ],
                    [0.0; 4],
                    0.0,
                    -1.0,
                    [channel(16), channel(8), channel(0), channel(24)],
                    light,
                );
            }
            let alpha = pack_channel(f32::from(display.opacity) / 255.0);
            let light = light_flags(light);
            // `ARGB.scaleRGB(color, 0.25)` for the shadow, packed with the
            // layout.
            // TODO: a span's own `shadow_color` (`getShadowColor`), drawn even
            // without the shadow flag.
            let mut push = |z: f32, shadow: bool| {
                let plane = TextPlane {
                    origin: origin + axis_z * z,
                    axis_x,
                    axis_y,
                };
                place_quads(list, &plane, &layout.glyphs, light, |glyph| {
                    if shadow {
                        let [r, g, b] = glyph.shadow_rgb;
                        let quad = LocalQuad {
                            x: glyph.shadow_x,
                            y: glyph.shadow_y,
                            ..glyph.quad
                        };
                        (quad, [r, g, b, alpha])
                    } else {
                        let [r, g, b] = glyph.rgb;
                        (glyph.quad, [r, g, b, alpha])
                    }
                });
            };
            let text_z = if display.shadow {
                push(0.0, true);
                SHADOW_DEPTH
            } else {
                0.0
            };
            push(text_z, false);
        }
    });
}

/// Eternal: one glyph of a display laid out in its text space (aligned on
/// its line), with its span's colour and its shadow's place.
struct LaidGlyph {
    quad: LocalQuad,
    /// The quad's top-left moved down and right by its shadow offset, as
    /// `BakedSheetGlyph.renderChar` draws a drop shadow.
    shadow_x: f32,
    shadow_y: f32,
    /// The span's colour and its shadow's, packed; the display's opacity
    /// is the alpha.
    rgb: [u16; 3],
    shadow_rgb: [u16; 3],
}

/// Eternal: a display's text, split and laid out.
struct Layout {
    width: f32,
    height: f32,
    glyphs: Vec<LaidGlyph>,
}

/// `submitInner`'s lines, each aligned in the widest's width, placed as
/// `Font.drawInBatch` places a line's glyphs.
fn lay_out(
    lines: &[(Vec<TextSpan>, f32)],
    width: f32,
    align: Align,
    glyph_map: &GlyphMap,
) -> Layout {
    let mut glyphs = Vec::new();
    for (i, (line, line_w)) in lines.iter().enumerate() {
        let mut cur_x = match align {
            Align::Left => 0.0,
            Align::Right => width - line_w,
            Align::Center => width / 2.0 - line_w / 2.0,
        };
        let line_y = i as f32 * LINE_HEIGHT;
        for span in line {
            let font_set = glyph_map.font_set(span.font.as_deref());
            for ch in span.text.chars() {
                let gi = glyph_map.glyph_in(font_set, ch);
                if gi.pixel_w > 0 && gi.pixel_h > 0 {
                    let offsets: &[f32] = if span.bold {
                        &[0.0, gi.bold_offset]
                    } else {
                        &[0.0]
                    };
                    let [r, g, b, _] = span.color;
                    let rgb = [r, g, b].map(pack_channel);
                    let shadow_rgb = [r * 0.25, g * 0.25, b * 0.25].map(pack_channel);
                    for &offset in offsets {
                        let (x, y) = (cur_x + gi.left + offset, line_y + gi.top);
                        glyphs.push(LaidGlyph {
                            quad: LocalQuad::glyph(x, y, &gi),
                            shadow_x: x + gi.shadow_offset,
                            shadow_y: y + gi.shadow_offset,
                            rgb,
                            shadow_rgb,
                        });
                    }
                }
                cur_x += gi.advance;
                if span.bold {
                    cur_x += gi.bold_offset;
                }
            }
        }
    }
    Layout {
        width,
        height: lines.len() as f32 * LINE_HEIGHT - 1.0,
        glyphs,
    }
}

/// Eternal: layouts by their text's address, line width and alignment, each
/// holding its text so the address can't be reused while cached; one unused
/// a few hundred frames is dropped, and all of them when fonts reload.
#[derive(Default)]
struct Splits {
    map: foldhash::HashMap<(usize, u32, u8), (std::sync::Arc<[TextSpan]>, Layout, u32)>,
    frame: u32,
    glyph_map: u64,
}

thread_local! {
    static SPLITS: std::cell::RefCell<Splits> = Default::default();
}

impl Splits {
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

    fn get(
        &mut self,
        text: &std::sync::Arc<[TextSpan]>,
        line_width: f32,
        align: Align,
        lay_out: impl FnOnce() -> Layout,
    ) -> &Layout {
        let frame = self.frame;
        let key = (
            std::sync::Arc::as_ptr(text) as *const TextSpan as usize,
            line_width.to_bits(),
            align as u8,
        );
        let entry = self
            .map
            .entry(key)
            .or_insert_with(|| (text.clone(), lay_out(), frame));
        entry.2 = frame;
        &entry.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str) -> TextSpan {
        TextSpan::new(text.into(), [1.0; 4])
    }

    /// Text wraps to the line width, each line measured; empty text has no
    /// lines, so no background.
    #[test]
    fn lines_wrap_to_the_line_width() {
        let width = |spans: &[TextSpan]| -> f32 {
            spans
                .iter()
                .map(|s| s.text.chars().count() as f32 * 6.0)
                .sum()
        };
        let (lines, widest) = split_lines(&[span("aaa bb")], 20.0, &width, &width);
        let texts: Vec<_> = lines
            .iter()
            .map(|(l, w)| (l[0].text.as_str(), *w))
            .collect();
        assert_eq!(texts, [("aaa", 18.0), ("bb", 12.0)]);
        assert_eq!(widest, 18.0);
        assert!(split_lines(&[span("")], 20.0, &width, &width).0.is_empty());
    }
}
