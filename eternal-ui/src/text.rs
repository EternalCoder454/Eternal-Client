//! A GPUI text system over the game's own Minecraft font.
//!
//! GPUI shapes and lays out text with it; nothing is rasterized here. Each
//! glyph GPUI paints reaches the atlas keyed by its character
//! ([`crate::atlas`]), and the host draws that character with the game's
//! glyph atlas, so text looks exactly like the rest of the game.
//!
//! Glyph advances come from the game: the host lends a measuring function
//! for the length of each call into GPUI ([`with_metrics`]).

use std::borrow::Cow;
use std::cell::Cell;

use anyhow::Result;
use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, FontWeight, GlyphId, LineLayout,
    Pixels, PlatformTextSystem, RenderGlyphParams, ShapedGlyph, ShapedGlyphs, ShapedRun, Size,
    TextRenderingMode, point, px, size,
};

/// Font pixels per em: the default font's 8px cell.
pub const EM: f32 = 8.0;
/// The baseline sits 7 font pixels down the cell.
const ASCENT: f32 = 7.0;
const DESCENT: f32 = 1.0;

/// The family name that draws without the drop shadow.
pub const FLAT_FAMILY: &str = "Minecraft Flat";
/// The default family: drawn with vanilla's drop shadow.
pub const FAMILY: &str = "Minecraft";

/// What a [`FontId`] carries, packed into its bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct FontStyle {
    pub bold: bool,
    pub italic: bool,
    pub shadow: bool,
}

impl FontStyle {
    pub(crate) fn from_id(id: FontId) -> Self {
        Self {
            bold: id.0 & 1 != 0,
            italic: id.0 & 2 != 0,
            shadow: id.0 & 4 == 0,
        }
    }

    fn id(self) -> FontId {
        FontId(
            usize::from(self.bold) | usize::from(self.italic) << 1 | usize::from(!self.shadow) << 2,
        )
    }
}

/// Measures one character in font pixels at [`EM`]: its advance, bold
/// included when asked.
pub type Measure<'a> = dyn Fn(char, bool) -> f32 + 'a;

thread_local! {
    static MEASURE: Cell<Option<*const Measure<'static>>> = const { Cell::new(None) };
}

/// Runs `body` with `measure` lent to the text system.
pub fn with_metrics<R>(measure: &Measure<'_>, body: impl FnOnce() -> R) -> R {
    struct Restore(Option<*const Measure<'static>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MEASURE.with(|cell| cell.set(self.0));
        }
    }
    // SAFETY: the pointer is only read while `body` runs, during which
    // `measure` is borrowed; `Restore` clears it again, panics included.
    let erased: *const Measure<'static> =
        unsafe { std::mem::transmute(measure as *const Measure<'_>) };
    let _restore = Restore(MEASURE.with(|cell| cell.replace(Some(erased))));
    body()
}

fn advance(ch: char, bold: bool) -> f32 {
    MEASURE.with(|cell| match cell.get() {
        // SAFETY: set only for the extent of `with_metrics`'s borrow.
        Some(measure) => unsafe { (*measure)(ch, bold) },
        // Outside a host call: the default font's common width.
        None => 6.0,
    })
}

#[derive(Default)]
pub struct MinecraftTextSystem;

impl PlatformTextSystem for MinecraftTextSystem {
    fn add_fonts(&self, _fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        Ok(())
    }

    fn all_font_names(&self) -> Vec<String> {
        vec![FAMILY.into(), FLAT_FAMILY.into()]
    }

    /// Every family resolves to the Minecraft font.
    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        Ok(FontStyle {
            bold: descriptor.weight >= FontWeight::SEMIBOLD,
            italic: descriptor.style != gpui::FontStyle::Normal,
            shadow: descriptor.family.as_ref() != FLAT_FAMILY,
        }
        .id())
    }

    fn font_metrics(&self, _font_id: FontId) -> FontMetrics {
        FontMetrics {
            units_per_em: EM as u32,
            ascent: ASCENT,
            descent: -DESCENT,
            line_gap: 1.0,
            underline_position: -1.0,
            underline_thickness: 1.0,
            cap_height: ASCENT,
            x_height: 5.0,
            bounding_box: Bounds {
                origin: point(0.0, -DESCENT),
                size: size(EM, EM),
            },
        }
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        let width = self.advance(font_id, glyph_id)?.width;
        Ok(Bounds {
            origin: point(0.0, -DESCENT),
            size: size(width, EM),
        })
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        let ch = char::from_u32(glyph_id.0).unwrap_or('?');
        Ok(size(advance(ch, FontStyle::from_id(font_id).bold), 0.0))
    }

    fn glyph_for_char(&self, _font_id: FontId, ch: char) -> Option<GlyphId> {
        Some(GlyphId(ch as u32))
    }

    /// The glyph's cell, top-left relative to the baseline origin. Spaces
    /// get no bounds, so GPUI paints nothing for them.
    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        let ch = char::from_u32(params.glyph_id.0).unwrap_or('?');
        if ch.is_whitespace() {
            return Ok(Bounds::default());
        }
        let unit = params.font_size.as_f32() * params.scale_factor / EM;
        let width = advance(ch, FontStyle::from_id(params.font_id).bold) * unit;
        Ok(Bounds {
            origin: point(
                DevicePixels(0),
                DevicePixels(-(ASCENT * unit).round() as i32),
            ),
            size: size(
                DevicePixels(width.ceil().max(1.0) as i32),
                DevicePixels((EM * unit).round().max(1.0) as i32),
            ),
        })
    }

    /// Never sampled: the host draws the character itself.
    fn rasterize_glyph(
        &self,
        _params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        Ok((raster_bounds.size, Vec::new()))
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let unit = font_size.as_f32() / EM;
        let mut x = 0.0;
        let mut offset = 0;
        let mut shaped = Vec::with_capacity(runs.len());
        for run in runs {
            let end = (offset + run.len).min(text.len());
            let bold = FontStyle::from_id(run.font_id).bold;
            let mut glyphs = ShapedGlyphs::with_capacity(run.len);
            for (index, ch) in text[offset..end].char_indices() {
                glyphs.push(ShapedGlyph {
                    id: GlyphId(ch as u32),
                    position: point(px(x), px(0.0)),
                    index: offset + index,
                    is_emoji: false,
                });
                x += advance(ch, bold) * unit;
            }
            shaped.push(ShapedRun {
                font_id: run.font_id,
                glyphs,
            });
            offset = end;
        }
        LineLayout {
            font_size,
            width: px(x),
            ascent: px(ASCENT * unit),
            descent: px(DESCENT * unit),
            runs: shaped,
            len: text.len(),
        }
    }

    fn recommended_rendering_mode(
        &self,
        _font_id: FontId,
        _font_size: Pixels,
    ) -> TextRenderingMode {
        TextRenderingMode::Grayscale
    }
}
