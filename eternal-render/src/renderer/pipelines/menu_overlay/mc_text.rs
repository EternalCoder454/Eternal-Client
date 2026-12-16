//! Minecraft text: formatting effects, glyphs, tooltips and their boxes.

#[allow(unused_imports)]
use super::*;

/// Vanilla `Font`'s persistent `RandomSource` (LegacyRandomSource), drawn once
/// per obfuscated glyph.
#[derive(Clone, Copy)]
pub(super) struct ObfuscationRng {
    pub(super) seed: u64,
}

impl ObfuscationRng {
    pub(super) const MASK: u64 = (1u64 << 48) - 1;
    pub(super) const MULTIPLIER: u64 = 25_214_903_917;
    pub(super) const INCREMENT: u64 = 11;

    pub(super) fn new(seed: u64) -> Self {
        Self {
            seed: (seed ^ 0x5DEECE66D) & Self::MASK,
        }
    }

    pub(super) fn next_bits(&mut self, bits: u32) -> u32 {
        self.seed = self
            .seed
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::INCREMENT)
            & Self::MASK;
        (self.seed >> (48 - bits)) as u32
    }

    pub(super) fn next_int(&mut self, bound: usize) -> usize {
        debug_assert!(bound > 0 && bound <= i32::MAX as usize);
        let bound = bound as u32;
        if bound.is_power_of_two() {
            return (((bound as u64) * (self.next_bits(31) as u64)) >> 31) as usize;
        }
        loop {
            let bits = self.next_bits(31);
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(bound - 1) < (1 << 31) {
                return value as usize;
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct McTextSources<'a> {
    pub(super) gm: &'a GlyphMap,
    pub(super) dynamic_regions: &'a std::collections::HashMap<String, [f32; 4]>,
    pub(super) sprite_atlas: &'a SpriteAtlas,
}

/// The side of the atlas cell an inline object's tile is packed into.
pub const ATLAS_CELL: u32 = 64;

/// Whether the object has a glyph at all: a player head always does, an atlas
/// sprite only in one of the atlases the client stitches
/// (`AtlasManager.KNOWN_ATLASES`).
pub(super) fn object_has_glyph(object: &InlineObject) -> bool {
    match object {
        InlineObject::Player { .. } => true,
        InlineObject::AtlasSprite { atlas, .. } => {
            crate::renderer::object_glyph::is_known_atlas(atlas)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct McTextDraw {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) scale: f32,
    pub(super) drop_shadow: bool,
}

/// Where a tooltip was asked for, in framebuffer pixels.
#[derive(Clone, Copy)]
pub(super) struct McTooltipDraw {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) scale: f32,
    pub(super) screen_w: f32,
    pub(super) screen_h: f32,
    pub(super) widget: Option<(f32, f32)>,
    /// Eternal: the wheel scrolls it when it is taller or wider than the
    /// screen; false for a tooltip drawn inside another.
    pub(super) scrollable: bool,
}

/// A laid-out tooltip, in framebuffer pixels.
pub(super) struct TooltipBox {
    pub(super) text_x: f32,
    pub(super) text_y: f32,
    /// Background and frame rect, `[x, y, w, h]`.
    pub(super) bg: [f32; 4],
}

/// Eternal: the shulker half of a `ShulkerTooltip` element.
pub(super) struct ShulkerImage<'a> {
    pub(super) title: &'a [TextSpan],
    pub(super) items: &'a [pomme_item::ItemStack],
    pub(super) item_icons: &'a [ItemIcon],
    pub(super) tint: [f32; 3],
    pub(super) footer: &'a [TooltipLine],
}

/// The bundle half of a `BundleTooltip` element.
pub(super) struct BundleImage<'a> {
    pub(super) title: &'a [TextSpan],
    pub(super) items: &'a [pomme_item::ItemStack],
    pub(super) item_icons: &'a [ItemIcon],
    pub(super) selected: i32,
    pub(super) weight: eternal_game::player::bundle::Frac,
    pub(super) footer: &'a [TooltipLine],
}

/// `DefaultTooltipPositioner`, in gui units.
pub(super) fn default_tooltip_position(
    cursor: (i32, i32),
    (screen_w, screen_h): (i32, i32),
    (w, h): (i32, i32),
) -> (i32, i32) {
    let (mut x, mut y) = (cursor.0 + 12, cursor.1 - 12);
    if x + w > screen_w {
        x = (x - 24 - w).max(4);
    }
    if y + h + 3 > screen_h {
        y = screen_h - h - 3;
    }
    (x, y)
}

/// `MenuTooltipPositioner` for a widget `height` tall at `top`, in gui units:
/// below the widget, or above it where there is no room below.
pub(super) fn menu_tooltip_position(
    cursor: (i32, i32),
    (screen_w, screen_h): (i32, i32),
    (w, h): (i32, i32),
    (top, height): (i32, i32),
) -> (i32, i32) {
    let offset = |y: i32, widget_y: i32| {
        let distance = (y - widget_y).abs().min(height) as f32 / height as f32;
        let from = (height - 3) as f32;
        (from + distance * (5.0 - from)).round() as i32
    };
    let mut x = cursor.0 + 12;
    if x + w > screen_w - 5 {
        x = (cursor.0 - 12 - w).max(9);
    }
    let y = cursor.1 + 3;
    let padded_h = h + 3 + 3;
    let bottom = top + height;
    let lowest = bottom + 3 + offset(0, 0);
    let y = if lowest + padded_h <= screen_h - 5 {
        y + offset(y, top)
    } else {
        y - (padded_h + offset(y, bottom))
    };
    (x, y)
}

/// The tooltip's positioner then `TooltipRenderUtil.extractTooltipBackground`
/// (PADDING 3, MARGIN 9) around a `content_w` x `content_h` box. Positioning
/// runs in whole gui units of `px` framebuffer pixels, as vanilla's does.
/// Eternal: [`tooltip_box`], scrolled by the wheel when it is taller or wider
/// than the screen. A tooltip that fits is laid out as it always was; one that
/// doesn't starts at the screen's top left edge and moves with the scroll,
/// which can't go past either end. `sig` tells this tooltip's item from
/// another's, which starts at the top again.
pub(super) fn scrolled_tooltip_box(
    draw: McTooltipDraw,
    px: f32,
    (content_w, content_h): (f32, f32),
    sig: u64,
) -> TooltipBox {
    let mut layout = tooltip_box(draw, px, content_w, content_h);
    if !draw.scrollable {
        return layout;
    }
    let over = (
        (layout.bg[2] - draw.screen_w).max(0.0),
        (layout.bg[3] - draw.screen_h).max(0.0),
    );
    if over == (0.0, 0.0) {
        return layout;
    }
    let (scroll_x, scroll_y) = crate::renderer::tooltip_scroll::layout(sig, over, px);
    let inset = layout.text_x - layout.bg[0];
    if over.0 > 0.0 {
        layout.bg[0] = -scroll_x;
        layout.text_x = layout.bg[0] + inset;
    }
    if over.1 > 0.0 {
        layout.bg[1] = -scroll_y;
        layout.text_y = layout.bg[1] + inset;
    }
    layout
}

pub(super) fn tooltip_box(
    draw: McTooltipDraw,
    px: f32,
    content_w: f32,
    content_h: f32,
) -> TooltipBox {
    let gui = |v: f32| (v / px).round() as i32;
    // `Window.guiScaledWidth` rounds up; the cursor's gui position truncates.
    let screen = (
        (draw.screen_w / px).ceil() as i32,
        (draw.screen_h / px).ceil() as i32,
    );
    let cursor = ((draw.x / px).floor() as i32, (draw.y / px).floor() as i32);
    let size = (gui(content_w), gui(content_h));
    let (x, y) = match draw.widget {
        Some((top, height)) => menu_tooltip_position(cursor, screen, size, (gui(top), gui(height))),
        None => default_tooltip_position(cursor, screen, size),
    };
    let (text_x, text_y) = (x as f32 * px, y as f32 * px);
    let inset = (3.0 + 9.0) * px;
    TooltipBox {
        text_x,
        text_y,
        bg: [
            text_x - inset,
            text_y - inset,
            content_w + inset * 2.0,
            content_h + inset * 2.0,
        ],
    }
}

/// `localY += line.getHeight(font) + (i == 0 ? 2 : 0)`: every line after the
/// first sits two pixels lower.
pub(super) fn tooltip_line_y(text_y: f32, index: usize, line_h: f32, px: f32) -> f32 {
    text_y + index as f32 * line_h + if index > 0 { 2.0 * px } else { 0.0 }
}

/// Advance of an inline object glyph in font pixels (vanilla
/// `PlainTextRenderable` is 8 wide).
pub(super) fn inline_object_advance(bold: bool) -> f32 {
    8.0 + if bold { 1.0 } else { 0.0 }
}

/// Summed advance of `text` in font pixels.
pub(super) fn run_advance(
    gm: &GlyphMap,
    text: &str,
    font: Option<&str>,
    bold: bool,
    inline_objects: bool,
) -> f32 {
    let set = gm.font_set(font);
    text.chars()
        .map(|ch| {
            if ch == '\u{fffc}' && inline_objects {
                inline_object_advance(bold)
            } else {
                let glyph = gm.glyph_in(set, ch);
                glyph.advance + if bold { glyph.bold_offset } else { 0.0 }
            }
        })
        .sum()
}

/// An underline or strikethrough quad. Adjacent glyphs' effects that abut
/// with the same colors are merged into one quad.
pub(super) struct McEffect {
    pub(super) rect: [f32; 4],
    pub(super) color: [f32; 4],
    pub(super) shadow_color: Option<[f32; 4]>,
}

pub(super) fn add_mc_effect(
    effects: &mut Vec<McEffect>,
    rect: [f32; 4],
    color: [f32; 4],
    shadow_color: Option<[f32; 4]>,
) {
    if let Some(last) = effects.last_mut()
        && last.rect[2] == rect[0]
        && last.rect[1] == rect[1]
        && last.color == color
        && last.shadow_color == shadow_color
    {
        last.rect[2] = rect[2];
        return;
    }
    effects.push(McEffect {
        rect,
        color,
        shadow_color,
    });
}

pub(super) fn push_mc_text(
    verts: &mut Vec<Vertex>,
    sources: McTextSources<'_>,
    spans: &[TextSpan],
    draw: McTextDraw,
    obfuscation_rng: &mut ObfuscationRng,
    drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
) {
    let McTextDraw {
        x,
        y,
        scale,
        drop_shadow,
    } = draw;
    let McTextSources {
        gm,
        dynamic_regions,
        sprite_atlas,
    } = sources;
    let px_scale = scale / gm.cell_h as f32;

    let mut cx = x;
    let mut cy = y;
    let mut line = 0u32;
    // Vanilla draws every glyph before the effects.
    let mut strikethroughs = Vec::new();
    let mut underlines = Vec::new();

    'spans: for span in spans {
        let mut span_position = 0u64;
        let font = span.font.as_deref();
        let font_set = gm.font_set(font);
        // Vanilla `PreparedTextBuilder.getShadowColor`: an explicit style
        // shadow always draws (alpha scaled by the text's); the default 25%
        // shadow only with drop shadow.
        let shadow_color = match span.shadow_color {
            Some(mut explicit) => {
                explicit[3] *= span.color[3];
                Some(explicit)
            }
            None => drop_shadow.then(|| {
                [
                    span.color[0] * 0.25,
                    span.color[1] * 0.25,
                    span.color[2] * 0.25,
                    span.color[3],
                ]
            }),
        };

        for ch in span.text.chars() {
            if ch == '\n' {
                cx = x;
                line += 1;
                span_position = 0;
                cy = y + line as f32 * (scale + 2.0 * px_scale);
                if line >= 2 {
                    break 'spans;
                }
                continue;
            }

            let effect_x0 = if span_position == 0 {
                cx - px_scale
            } else {
                cx
            };
            span_position = span_position.wrapping_add(1);
            let advance = if ch == '\u{fffc}'
                && let Some(object) = span.inline_object.as_ref()
                && object_has_glyph(object)
            {
                let glyph_w = 8.0 * px_scale;
                let sx = cx.round();
                let sy = (cy - px_scale).round();
                let key = object.atlas_key();
                let fallback = match object {
                    InlineObject::Player { uuid, name, .. } => SpriteId::DefaultHead(
                        default_skin::for_profile(*uuid, name.as_deref()) as u8,
                    ),
                    InlineObject::AtlasSprite { .. } => SpriteId::UnknownServer,
                };
                let mut draw_object = |dx: f32, color: [f32; 4]| {
                    push_atlas_image(
                        verts,
                        dynamic_regions,
                        sprite_atlas,
                        &key,
                        fallback,
                        sx + dx,
                        sy + dx,
                        glyph_w,
                        color,
                    );
                };
                if let Some(shadow_color) = shadow_color {
                    draw_object(px_scale, shadow_color);
                }
                draw_object(0.0, span.color);
                drawn_objects.entry(key).or_insert_with(|| object.clone());
                inline_object_advance(span.bold) * px_scale
            } else {
                let gi = if ch == '\u{fffc}' && span.inline_object.is_some() {
                    // `FontManager.getSpriteFont`: an atlas with no provider
                    // renders the missing-font glyph.
                    gm.missing()
                } else if span.obfuscated && ch != ' ' {
                    let width = gm.glyph_in(font_set, ch).advance.ceil() as i32;
                    gm.random_glyph(width, font_set, |len| obfuscation_rng.next_int(len))
                } else {
                    gm.glyph_in(font_set, ch)
                };
                push_mc_glyph_quads(verts, &gi, [cx, cy], px_scale, span, shadow_color);
                (gi.advance + if span.bold { gi.bold_offset } else { 0.0 }) * px_scale
            };

            if span.strikethrough {
                let rect = [
                    effect_x0,
                    cy + 3.5 * px_scale,
                    cx + advance,
                    cy + 4.5 * px_scale,
                ];
                add_mc_effect(&mut strikethroughs, rect, span.color, shadow_color);
            }
            if span.underline {
                let rect = [
                    effect_x0,
                    cy + 8.0 * px_scale,
                    cx + advance,
                    cy + 9.0 * px_scale,
                ];
                add_mc_effect(&mut underlines, rect, span.color, shadow_color);
            }
            cx += advance;
        }
    }

    for effect in strikethroughs.iter().chain(&underlines) {
        push_mc_effect(verts, effect, px_scale);
    }
}

/// Vanilla `BakedSheetGlyph.renderChar`: the shadow copy, then the glyph, each
/// doubled at the bold offset.
pub(super) fn push_mc_glyph_quads(
    verts: &mut Vec<Vertex>,
    gi: &GlyphInfo,
    origin: [f32; 2],
    px_scale: f32,
    span: &TextSpan,
    shadow_color: Option<[f32; 4]>,
) {
    if gi.pixel_w == 0 || gi.pixel_h == 0 {
        return;
    }
    // `BakedSheetGlyph.render` shears each edge by 1 - 0.25 * its y.
    let shear = if span.italic {
        [
            (1.0 - 0.25 * gi.top) * px_scale,
            (1.0 - 0.25 * (gi.top + gi.draw_h)) * px_scale,
        ]
    } else {
        [0.0, 0.0]
    };
    let quad = GlyphQuad {
        w: (gi.draw_w * px_scale).round(),
        h: (gi.draw_h * px_scale).round(),
        exact_size: [gi.draw_w * px_scale, gi.draw_h * px_scale],
        layer: gi.atlas_layer,
        uv: gi.uv_bounds(),
        colored: gi.colored,
        shear,
    };
    let ex = origin[0] + gi.left * px_scale;
    let ey = origin[1] + gi.top * px_scale;
    let (sx, sy) = (ex.round(), ey.round());
    let bold = span.bold.then_some(gi.bold_offset * px_scale);
    let mut draw = |offset: f32, color: [f32; 4]| {
        let exact = [ex + offset, ey + offset];
        push_mc_glyph(verts, &quad, [sx + offset, sy + offset], exact, color);
        if let Some(bold) = bold {
            let exact = [exact[0] + bold, exact[1]];
            push_mc_glyph(
                verts,
                &quad,
                [sx + offset + bold, sy + offset],
                exact,
                color,
            );
        }
    };
    if let Some(shadow_color) = shadow_color {
        draw(gi.shadow_offset * px_scale, shadow_color);
    }
    draw(0.0, span.color);
}

pub(super) fn push_mc_effect(verts: &mut Vec<Vertex>, effect: &McEffect, shadow_offset: f32) {
    let [x0, y0, x1, y1] = effect.rect;
    let (w, h) = (x1 - x0, y1 - y0);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    if let Some(shadow_color) = effect.shadow_color {
        push_mc_fill(
            verts,
            x0 + shadow_offset,
            y0 + shadow_offset,
            w,
            h,
            shadow_color,
        );
    }
    push_mc_fill(verts, x0, y0, w, h, effect.color);
}

/// A hard-edged effect quad: the same fill `push_rect` emits at radius 0.
pub(super) fn push_mc_fill(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: [f32; 4],
) {
    push_quad(
        verts,
        x,
        y,
        w,
        h,
        0.0,
        0.0,
        1.0,
        1.0,
        premultiplied(color),
        10.0,
        [0.0, 0.0],
        0.0,
    );
}

#[derive(Clone, Copy)]
pub(super) struct GlyphQuad {
    pub(super) w: f32,
    pub(super) h: f32,
    /// The size before rounding to pixels, for a pack's core text shader.
    pub(super) exact_size: [f32; 2],
    pub(super) layer: u32,
    pub(super) uv: [f32; 4],
    pub(super) colored: bool,
    /// Italic x offset of the top and bottom edges.
    pub(super) shear: [f32; 2],
}

/// A glyph quad's six vertices: top left, top right, bottom left, top
/// right, bottom right, bottom left. Each also carries its corner before
/// rounding to pixels, in `rect_size[1]` and `corner_radius`, which glyphs
/// don't otherwise use: a pack's core text shader gets vanilla's exact GUI
/// positions from them ([`MenuOverlayPipeline::draw_prepared`]).
pub(super) fn push_mc_glyph(
    verts: &mut Vec<Vertex>,
    quad: &GlyphQuad,
    [x, y]: [f32; 2],
    [ex, ey]: [f32; 2],
    color: [f32; 4],
) {
    let GlyphQuad {
        w,
        h,
        exact_size: [ew, eh],
        layer,
        uv: [u0, v0, u1, v1],
        colored,
        shear: [top, bottom],
    } = *quad;
    let corners = |x: f32, y: f32, w: f32, h: f32| {
        [
            [x + top, y],
            [x + w + top, y],
            [x + bottom, y + h],
            [x + w + top, y],
            [x + w + bottom, y + h],
            [x + bottom, y + h],
        ]
    };
    let positions = corners(x, y, w, h);
    let exact = corners(ex, ey, ew, eh);
    let uvs = [[u0, v0], [u1, v0], [u0, v1], [u1, v0], [u1, v1], [u0, v1]];
    for i in 0..6 {
        verts.push(Vertex {
            pos: positions[i],
            uv: uvs[i],
            color,
            mode: if colored { GLYPH_COLORED } else { GLYPH_GRAY },
            rect_size: [layer as f32, exact[i][0]],
            corner_radius: exact[i][1],
        });
    }
}

/// The modes of a gray and a colored glyph's vertices (the fragment
/// shader's 4.0 and 4.25), which only [`push_mc_glyph`] writes.
pub(super) const GLYPH_GRAY: f32 = 4.0;
pub(super) const GLYPH_COLORED: f32 = 4.25;

pub(super) fn is_glyph(vertex: &Vertex) -> bool {
    vertex.mode == GLYPH_GRAY || vertex.mode == GLYPH_COLORED
}

/// A plain fill's mode, its colour premultiplied ([`push_rect`]).
pub(super) const FILL_MODE: f32 = 10.0;
/// A GUI sprite's mode, sampling the sprite atlas.
pub(super) const SPRITE_MODE: f32 = 2.0;
