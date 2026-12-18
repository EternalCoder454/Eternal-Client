use eternal_terrain::chunk::block_lighter::LightLevels;
use eternal_text::font::{FontSetData, GlyphMap};
use eternal_text::text::{TextSpan, font_spans};
use glam::DVec3;

use crate::renderer::pipelines::world_text::{
    LocalQuad, MAX_WORLD_TEXT_QUADS, QuadList, SHARED_TAG_BIT, TextPlane, WorldTextQuads,
    light_flags, pack_color, place_quads, push_plain_quad,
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
    verts: &mut WorldTextQuads<'_>,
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
    // until it changes), their colours and flags packed, then only placed
    // in the world each frame, as vanilla `Font.drawInBatch` places them.
    // Text space (x right, y down) to world space, from the tag's centre.
    let (axis_x, axis_y) = (right * NAME_TAG_SCALE, -up * NAME_TAG_SCALE);
    // Eternal: the default font's set, looked up by name once a frame
    // rather than for every tag laid out.
    let default_set = glyph_map.font_set(None);
    LAYOUTS.with_borrow_mut(|layouts| {
        layouts.begin(glyph_map.id);
        for plate in nameplates {
            // Eternal: room for a 32-glyph tag, kept as when it was 128
            // vertices.
            if verts.len() + 32 > MAX_WORLD_TEXT_QUADS {
                break;
            }
            let to_cam = (camera_render_pos - plate.position).as_vec3();
            if to_cam.dot(forward) >= 0.0 {
                continue;
            }

            let layout = layouts.get(&plate.spans, glyph_map, default_set);
            let text_w = layout.text_w;
            if text_w <= 0.0 {
                continue;
            }
            let start_x = -text_w / 2.0;
            let center = (plate.position - anchor).as_vec3();
            let at = |x: f32, y: f32| center + (right * x - up * y) * NAME_TAG_SCALE;
            let plane = TextPlane {
                origin: center,
                axis_x,
                axis_y,
            };

            let light = plate.light.lane();
            // `LightCoordsUtil.lightCoordsWithEmission(light, 2)`.
            let emissive = LightLevels::new(plate.light.sky(), plate.light.block().max(2)).lane();

            // `Font`'s background: one pixel around the text, a line high.
            let push_bg = |verts: &mut QuadList<'_>, alpha: f32| {
                let corners = [
                    at(start_x - 1.0, -1.0) + away,
                    at(start_x + text_w + 1.0, -1.0) + away,
                    at(start_x + text_w + 1.0, 9.0) + away,
                    at(start_x - 1.0, 9.0) + away,
                ];
                push_plain_quad(verts, corners, [0.0, 0.0, 0.0, alpha], light);
            };
            // The text at full or half alpha, its flags with `flags`.
            let push_text = |verts: &mut QuadList<'_>, half: bool, flags: u32| {
                place_quads(verts, &plane, &layout.glyphs, flags, |glyph| {
                    (glyph.quad, if half { glyph.half } else { glyph.color })
                });
            };

            // `SubmitNodeCollection.submitNameTag` at the default text
            // background opacity, 0.25, so text alpha 0.5.
            // TODO: the Text Background option, once Pomme has it.
            if plate.discrete {
                push_bg(&mut verts.depth_tested, 0.25);
                push_text(&mut verts.depth_tested, true, light_flags(light));
            } else if share_text {
                // Eternal: the text once, as the depth-tested pass draws it;
                // the see-through pass halves its alpha and has no light to
                // differ. Half the vertices a tag wrote, every frame.
                push_bg(&mut verts.see_through, 0.25);
                push_text(
                    &mut verts.shared,
                    false,
                    light_flags(emissive) | SHARED_TAG_BIT,
                );
            } else {
                push_bg(&mut verts.see_through, 0.25);
                push_text(&mut verts.see_through, true, light_flags(light));
                push_text(&mut verts.depth_tested, false, light_flags(emissive));
            }
        }
    });
}

/// Eternal: one glyph of a tag laid out in text space (x from the tag's
/// centre, y down), with its span's colour packed at full and half alpha.
struct LaidGlyph {
    quad: LocalQuad,
    color: [u16; 4],
    half: [u16; 4],
}

struct Layout {
    text_w: f32,
    glyphs: Vec<LaidGlyph>,
}

/// Eternal: tag layouts by their text's address, each holding its text so
/// the address can't be reused while cached. A layout is dropped once
/// nothing else holds its text (the game has moved on to new text or
/// forgotten the entity) and it went unused a few hundred frames, and all
/// of them when fonts reload. Dropping by frames alone laid out again every
/// tag that was off screen or out of range for half a second at a hub's
/// frame rate, each time the camera turned back to them.
///
/// The layouts sit in slots, and the game hands its tags in the same order
/// frame after frame (its entity list's), so each tag is first looked for
/// where last frame's sequence has the next one: a busy hub's tags are
/// found without hashing, and in the order their slots were made, rather
/// than probing the map at a random place for every tag.
#[derive(Default)]
struct Layouts {
    /// The slot of each text's layout, by the text's address.
    index: foldhash::HashMap<usize, u32>,
    slots: Vec<Option<Slot>>,
    /// Emptied slots, for the next new layouts.
    free: Vec<u32>,
    /// The slots last frame's tags used, in their order, and this frame's.
    last_order: Vec<u32>,
    order: Vec<u32>,
    /// Where in `last_order` the next tag is expected.
    cursor: usize,
    frame: u32,
    glyph_map: u64,
}

struct Slot {
    text: std::sync::Arc<[TextSpan]>,
    layout: Layout,
    /// The frame the layout was last used in, and its place in that frame's
    /// order.
    seen: u32,
    place: u32,
}

/// The cache's key for `text`: its address.
fn text_key(text: &std::sync::Arc<[TextSpan]>) -> usize {
    std::sync::Arc::as_ptr(text) as *const TextSpan as usize
}

thread_local! {
    static LAYOUTS: std::cell::RefCell<Layouts> = Default::default();
}

/// Eternal: frames a layout whose text nothing else holds is kept unused.
const UNUSED_FRAMES: u32 = 512;

/// Eternal: whether a cached layout stays: its text is still held
/// elsewhere (`holders`, the cache's own copy counted), or it was used in
/// the last [`UNUSED_FRAMES`].
fn keeps_layout(holders: usize, frame: u32, seen: u32) -> bool {
    holders > 1 || frame.wrapping_sub(seen) < UNUSED_FRAMES
}

impl Layouts {
    fn begin(&mut self, glyph_map: u64) {
        self.frame = self.frame.wrapping_add(1);
        std::mem::swap(&mut self.last_order, &mut self.order);
        self.order.clear();
        self.cursor = 0;
        if self.glyph_map != glyph_map {
            self.glyph_map = glyph_map;
            self.index.clear();
            self.slots.clear();
            self.free.clear();
            self.last_order.clear();
        }
        if self.frame % 256 == 0 {
            let frame = self.frame;
            for (slot, entry) in (0u32..).zip(&mut self.slots) {
                let Some(held) = entry else {
                    continue;
                };
                if !keeps_layout(std::sync::Arc::strong_count(&held.text), frame, held.seen) {
                    self.index.remove(&text_key(&held.text));
                    *entry = None;
                    self.free.push(slot);
                }
            }
        }
    }

    fn get(
        &mut self,
        text: &std::sync::Arc<[TextSpan]>,
        glyph_map: &GlyphMap,
        default_set: Option<&FontSetData>,
    ) -> &Layout {
        self.get_with(text, || lay_out(text, glyph_map, default_set))
    }

    /// `text`'s layout, made by `lay_out` if it has none.
    fn get_with(
        &mut self,
        text: &std::sync::Arc<[TextSpan]>,
        lay_out: impl FnOnce() -> Layout,
    ) -> &Layout {
        let frame = self.frame;
        let key = text_key(text);
        let expected = self.last_order.get(self.cursor).copied();
        let slot = match expected {
            Some(slot)
                if self.slots[slot as usize]
                    .as_ref()
                    .is_some_and(|held| text_key(&held.text) == key) =>
            {
                self.cursor += 1;
                slot
            }
            _ => match self.index.get(&key) {
                Some(&slot) => {
                    // Back in step after a tag that went missing: carry on
                    // from where this one was last frame.
                    if let Some(held) = &self.slots[slot as usize]
                        && held.seen == frame.wrapping_sub(1)
                    {
                        self.cursor = held.place as usize + 1;
                    }
                    slot
                }
                None => {
                    let filled = Slot {
                        text: text.clone(),
                        layout: lay_out(),
                        seen: frame,
                        place: 0,
                    };
                    let slot = match self.free.pop() {
                        Some(slot) => {
                            self.slots[slot as usize] = Some(filled);
                            slot
                        }
                        None => {
                            self.slots.push(Some(filled));
                            self.slots.len() as u32 - 1
                        }
                    };
                    self.index.insert(key, slot);
                    slot
                }
            },
        };
        let place = self.order.len() as u32;
        self.order.push(slot);
        let held = self.slots[slot as usize]
            .as_mut()
            .expect("an indexed layout's slot is filled");
        held.seen = frame;
        held.place = place;
        &held.layout
    }
}

/// `spans_width` and `Font.drawInBatch`'s glyph placement, without a
/// shadow. `default_set` is the default font's set, found once a frame.
fn lay_out(text: &[TextSpan], glyph_map: &GlyphMap, default_set: Option<&FontSetData>) -> Layout {
    let spans = font_spans(text);
    // Eternal: room for every glyph up front (bytes are at least chars, a
    // bold glyph is drawn twice), where the list grew a glyph at a time.
    let room: usize = spans
        .iter()
        .map(|span| span.text.len() << usize::from(span.bold))
        .sum();
    let mut laid = Vec::with_capacity(room);
    // Eternal: one pass, each glyph laid out from the text's left edge and
    // moved by the centring offset once the width is known; the sum is the
    // same, `start_x + (cur_x + left + offset)`, so the quads are too.
    // `spans_width`'s unrounded advance is the pen position at the end.
    let mut cur_x = 0.0f32;
    for span in spans.iter() {
        // Eternal: the default font, nearly every tag's, without hashing its
        // name again for each tag.
        let font_set = match span.font.as_deref() {
            None => default_set,
            font => glyph_map.font_set(font),
        };
        let [r, g, b, a] = span.color;
        let (color, half) = (pack_color([r, g, b, a]), pack_color([r, g, b, a * 0.5]));
        for ch in span.text.chars() {
            let gi = glyph_map.glyph_in(font_set, ch);
            if gi.pixel_w > 0 && gi.pixel_h > 0 {
                let offsets: &[f32] = if span.bold {
                    &[0.0, gi.bold_offset]
                } else {
                    &[0.0]
                };
                for &offset in offsets {
                    laid.push(LaidGlyph {
                        quad: LocalQuad::glyph(cur_x + gi.left + offset, gi.top, &gi),
                        color,
                        half,
                    });
                }
            }
            cur_x += gi.advance;
            if span.bold {
                cur_x += gi.bold_offset;
            }
        }
    }
    let text_w = cur_x.ceil();
    // The tag is centred on its anchor.
    let start_x = -text_w / 2.0;
    for glyph in &mut laid {
        glyph.quad.x = start_x + glyph.quad.x;
    }
    Layout {
        text_w,
        glyphs: laid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(name: &str) -> std::sync::Arc<[TextSpan]> {
        vec![TextSpan::new(name.into(), [1.0; 4])].into()
    }

    /// A layout to tell texts apart by: `text_w` is the text's number.
    fn numbered(i: usize) -> impl FnOnce() -> Layout {
        move || Layout {
            text_w: i as f32,
            glyphs: Vec::new(),
        }
    }

    /// Eternal: tags are found in last frame's order, out of order, after
    /// one goes missing and when new, each to its own layout every time.
    #[test]
    fn layouts_are_found_in_and_out_of_order() {
        let texts: Vec<_> = ["a", "b", "c", "d", "e"].into_iter().map(text).collect();
        let mut layouts = Layouts::default();
        let frames: [&[usize]; 6] = [
            &[0, 1, 2, 3, 4],
            &[0, 2, 3, 4],
            &[4, 0, 1, 2, 3],
            &[1, 0],
            &[1, 0],
            &[1, 0, 2],
        ];
        for frame in frames {
            layouts.begin(7);
            for &i in frame {
                let layout = layouts.get_with(&texts[i], numbered(i));
                assert_eq!(layout.text_w, i as f32);
            }
        }
        // The last frame was in step with the one before but for the new
        // tag on the end.
        assert_eq!(layouts.cursor, 2);
        assert_eq!(layouts.index.len(), texts.len());
        assert_eq!(layouts.slots.len(), texts.len());
        // New fonts lay every text out again.
        layouts.begin(8);
        assert_eq!(layouts.get_with(&texts[3], numbered(9)).text_w, 9.0);
    }

    /// Eternal: a layout stays while the game still holds its text, however
    /// long it goes unused, and otherwise for [`UNUSED_FRAMES`].
    #[test]
    fn layouts_stay_while_their_text_is_held() {
        assert!(keeps_layout(2, 10_000, 0));
        assert!(keeps_layout(1, 600, 100));
        assert!(!keeps_layout(1, 612, 100));
        // The frame count wraps.
        assert!(keeps_layout(1, 5, u32::MAX - 5));
        assert!(!keeps_layout(1, 600, u32::MAX - 5));
    }
}
