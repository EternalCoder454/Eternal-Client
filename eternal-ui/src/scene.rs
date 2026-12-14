//! GPUI's scene, flattened into draw commands the game's renderer knows.

use gpui::{Bounds, ContentMask, Corners, Hsla, PrimitiveBatch, ScaledPixels, Scene};

use crate::atlas::{EmbedAtlas, TileUse};
use crate::text::FontStyle;

/// A rectangle in device pixels: x, y, width, height.
pub type Rect = [f32; 4];

/// Straight (not premultiplied) RGBA.
pub type Rgba = [f32; 4];

#[derive(Clone, Debug, PartialEq)]
pub enum DrawCmd {
    /// Everything after this is clipped to the rect, until the next `Clip`.
    Clip(Option<Rect>),
    /// A filled, optionally rounded and bordered rectangle.
    Rect {
        rect: Rect,
        radius: f32,
        color: Rgba,
        border: Option<(f32, Rgba)>,
    },
    /// A soft drop shadow under `rect`.
    Shadow {
        rect: Rect,
        radius: f32,
        blur: f32,
        color: Rgba,
    },
    /// One Minecraft character, its cell's top-left at `(x, y)`, `size`
    /// device pixels per em.
    Glyph {
        x: f32,
        y: f32,
        ch: char,
        size: f32,
        style: FontStyle,
        color: Rgba,
    },
    /// The host's texture for `tag` ([`crate::sprites`]) stretched over the
    /// rect.
    Sprite { rect: Rect, tag: u32, opacity: f32 },
}

fn rect(bounds: &Bounds<ScaledPixels>) -> Rect {
    [
        bounds.origin.x.0,
        bounds.origin.y.0,
        bounds.size.width.0,
        bounds.size.height.0,
    ]
}

fn rgba(color: Hsla) -> Rgba {
    let c = color.to_rgb();
    [c.r, c.g, c.b, c.a]
}

fn radius(corners: &Corners<ScaledPixels>) -> f32 {
    corners
        .top_left
        .0
        .max(corners.top_right.0)
        .max(corners.bottom_left.0)
        .max(corners.bottom_right.0)
}

/// Tracks the clip so a `Clip` goes out only when it changes. A mask that
/// covers the whole viewport counts as no clip.
struct Clipper<'a> {
    out: &'a mut Vec<DrawCmd>,
    current: Option<Rect>,
    viewport: Rect,
}

impl Clipper<'_> {
    fn set(&mut self, mask: &ContentMask<ScaledPixels>) {
        let r = rect(&mask.bounds);
        let v = self.viewport;
        let clip =
            (r[0] > v[0] || r[1] > v[1] || r[0] + r[2] < v[2] || r[1] + r[3] < v[3]).then_some(r);
        if clip != self.current {
            self.current = clip;
            self.out.push(DrawCmd::Clip(clip));
        }
    }

    fn push(&mut self, mask: &ContentMask<ScaledPixels>, cmd: DrawCmd) {
        self.set(mask);
        self.out.push(cmd);
    }
}

/// `viewport` is the window's size in device pixels.
pub(crate) fn convert(scene: &Scene, atlas: &EmbedAtlas, viewport: (f32, f32)) -> Vec<DrawCmd> {
    let mut out = Vec::with_capacity(scene.quads.len() + scene.monochrome_sprites.len());
    let mut clip = Clipper {
        out: &mut out,
        current: None,
        viewport: [0.0, 0.0, viewport.0, viewport.1],
    };
    for batch in scene.batches() {
        match batch {
            PrimitiveBatch::Shadows(range) => {
                for shadow in &scene.shadows[range] {
                    clip.push(
                        &shadow.content_mask,
                        DrawCmd::Shadow {
                            rect: rect(&shadow.bounds),
                            radius: radius(&shadow.corner_radii),
                            blur: shadow.blur_radius.0,
                            color: rgba(shadow.color),
                        },
                    );
                }
            }
            PrimitiveBatch::Quads(range) => {
                for quad in &scene.quads[range] {
                    // Gradients and patterns fall back to their first colour.
                    let color = quad.background.as_solid().map_or([0.0; 4], rgba);
                    let width = quad.border_widths.top.0.max(quad.border_widths.left.0);
                    let border = (width > 0.0 && quad.border_color.a > 0.0)
                        .then(|| (width, rgba(quad.border_color)));
                    if color[3] <= 0.0 && border.is_none() {
                        continue;
                    }
                    clip.push(
                        &quad.content_mask,
                        DrawCmd::Rect {
                            rect: rect(&quad.bounds),
                            radius: radius(&quad.corner_radii),
                            color,
                            border,
                        },
                    );
                }
            }
            PrimitiveBatch::Underlines(range) => {
                for line in &scene.underlines[range] {
                    let mut r = rect(&line.bounds);
                    r[3] = line.thickness.0.max(1.0);
                    clip.push(
                        &line.content_mask,
                        DrawCmd::Rect {
                            rect: r,
                            radius: 0.0,
                            color: rgba(line.color),
                            border: None,
                        },
                    );
                }
            }
            PrimitiveBatch::MonochromeSprites { range, .. } => {
                for sprite in &scene.monochrome_sprites[range] {
                    if let TileUse::Glyph { ch, style } = atlas.tile_use(&sprite.tile) {
                        let r = rect(&sprite.bounds);
                        clip.push(
                            &sprite.content_mask,
                            DrawCmd::Glyph {
                                x: r[0],
                                y: r[1],
                                ch,
                                size: r[3],
                                style,
                                color: rgba(sprite.color),
                            },
                        );
                    }
                }
            }
            PrimitiveBatch::PolychromeSprites { range, .. } => {
                for sprite in &scene.polychrome_sprites[range] {
                    if let TileUse::Sprite(tag) = atlas.tile_use(&sprite.tile) {
                        clip.push(
                            &sprite.content_mask,
                            DrawCmd::Sprite {
                                rect: rect(&sprite.bounds),
                                tag,
                                opacity: sprite.opacity,
                            },
                        );
                    }
                }
            }
            PrimitiveBatch::Paths(_)
            | PrimitiveBatch::SubpixelSprites { .. }
            | PrimitiveBatch::Surfaces(_)
            | PrimitiveBatch::NativeViews(_) => {}
        }
    }
    if clip.current.is_some() {
        out.push(DrawCmd::Clip(None));
    }
    out
}
