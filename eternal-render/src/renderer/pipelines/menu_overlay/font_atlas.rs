//! The font atlas: glyph entries, building it, and 8x8 player faces.

#[allow(unused_imports)]
use super::*;

pub(super) struct GlyphEntry {
    pub(super) u0: f32,
    pub(super) v0: f32,
    pub(super) u1: f32,
    pub(super) v1: f32,
    pub(super) width_px: f32,
    pub(super) height_px: f32,
    /// Text layout at `RASTER_PX`: pen advance, and the bitmap's offset from
    /// the pen and from the line's top.
    pub(super) advance_px: f32,
    pub(super) left_px: f32,
    pub(super) top_px: f32,
}

pub(super) struct FontAtlas {
    pub(super) glyphs: HashMap<char, GlyphEntry>,
}

/// Both selected UI fonts, decoded and rasterized before live activation.
pub struct PreparedFontAtlas {
    pub(super) atlas: FontAtlas,
    pub(super) image: AtlasImage,
}

impl PreparedFontAtlas {
    pub fn prepare(resources: &dyn ResourceManager) -> Result<Self, String> {
        let (atlas, image) = build_font_atlas(resources)?;
        Ok(Self { atlas, image })
    }
}

pub(super) fn build_font_atlas(
    resources: &dyn ResourceManager,
) -> Result<(FontAtlas, AtlasImage), String> {
    let load_font = |id: &ResourceId| {
        let resource = resources
            .get_resource(id)
            .map_err(|error| format!("failed to resolve UI font {id}: {error}"))?
            .ok_or_else(|| format!("missing UI font {id}"))?;
        let content = resource.content();
        let mut bytes = Vec::new();
        content
            .open()
            .map_err(|error| error.to_string())?
            .read_to_end(&mut bytes)
            .map_err(|source| {
                ResourceError::Io {
                    operation: "read UI font",
                    id: Some(id.clone()),
                    origin: content.origin().clone(),
                    source,
                }
                .to_string()
            })?;
        fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).map_err(|error| {
            format!(
                "failed to parse UI font {id} from {:?}: {error}",
                content.origin()
            )
        })
    };
    let font = load_font(&POMME_UI_FONT)?;
    let icon_font = load_font(&POMME_ICONS_FONT)?;

    let mut glyphs = HashMap::new();
    let mut pixels = vec![0u8; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize];
    let mut cursor_x = 0u32;
    let mut cursor_y = 0u32;
    let mut row_height = 0u32;

    let ascent = font
        .horizontal_line_metrics(RASTER_PX)
        .map_or(RASTER_PX, |m| m.ascent);
    let text_chars: Vec<(char, &fontdue::Font)> = (' '..='~').map(|ch| (ch, &font)).collect();
    let icon_chars: Vec<(char, &fontdue::Font)> = [
        ICON_USER,
        ICON_LINK,
        ICON_PAINTBRUSH,
        ICON_GEAR,
        ICON_GLOBE,
        ICON_COMMENT,
        ICON_CODE,
        ICON_CHECK,
        ICON_USERS,
        ICON_LANGUAGE,
        ICON_UNIVERSAL_ACCESS,
        ICON_DOWNLOAD,
        ICON_RETRY,
        ICON_PLAY,
        ICON_ENVELOPE,
    ]
    .iter()
    .map(|&ch| (ch, &icon_font))
    .collect();

    for (ch, raster_font) in text_chars.iter().chain(icon_chars.iter()) {
        let (metrics, bitmap) = raster_font.rasterize(*ch, RASTER_PX);

        if cursor_x + metrics.width as u32 + 1 > ATLAS_SIZE {
            cursor_x = 0;
            cursor_y += row_height + 1;
            row_height = 0;
        }

        if cursor_y + metrics.height as u32 + 1 > ATLAS_SIZE {
            break;
        }

        for row in 0..metrics.height {
            for col in 0..metrics.width {
                let src = row * metrics.width + col;
                let dst_x = cursor_x + col as u32;
                let dst_y = cursor_y + row as u32;
                let dst = ((dst_y * ATLAS_SIZE + dst_x) * 4) as usize;
                let a = bitmap[src];
                pixels[dst] = 255;
                pixels[dst + 1] = 255;
                pixels[dst + 2] = 255;
                pixels[dst + 3] = a;
            }
        }

        let inv = 1.0 / ATLAS_SIZE as f32;
        glyphs.insert(
            *ch,
            GlyphEntry {
                u0: cursor_x as f32 * inv,
                v0: cursor_y as f32 * inv,
                u1: (cursor_x + metrics.width as u32) as f32 * inv,
                v1: (cursor_y + metrics.height as u32) as f32 * inv,
                width_px: metrics.width as f32,
                height_px: metrics.height as f32,
                advance_px: metrics.advance_width,
                left_px: metrics.xmin as f32,
                top_px: ascent - (metrics.ymin + metrics.height as i32) as f32,
            },
        );

        row_height = row_height.max(metrics.height as u32);
        cursor_x += metrics.width as u32 + 1;
    }

    Ok((
        FontAtlas { glyphs },
        AtlasImage {
            pixels,
            width: ATLAS_SIZE,
            height: ATLAS_SIZE,
        },
    ))
}

/// Extract an 8x8 RGBA player face (front face at (8,8) with the hat layer at
/// (40,8) composited over it) from a wide player skin. `None` if the skin is
/// too small. Shared by the Steve-head sprite and live friend faces.
pub fn extract_face_8x8(rgba: &[u8], sw: u32, sh: u32) -> Option<Vec<u8>> {
    extract_face_8x8_with_hat(rgba, sw, sh, true)
}

pub fn extract_face_8x8_with_hat(rgba: &[u8], sw: u32, sh: u32, hat: bool) -> Option<Vec<u8>> {
    // Skins are 64x64 (or 64x32 legacy); both have the face/hat in the
    // top-left.
    if sw < 48 || sh < 16 {
        return None;
    }
    let mut out = vec![0u8; 8 * 8 * 4];
    for y in 0..8u32 {
        for x in 0..8u32 {
            let face_off = (((8 + y) * sw + (8 + x)) * 4) as usize;
            let dst = ((y * 8 + x) * 4) as usize;
            out[dst..dst + 4].copy_from_slice(&rgba[face_off..face_off + 4]);
            if hat {
                // Composite hat over face (ignore fully transparent hat
                // pixels).
                let hat_off = (((8 + y) * sw + (40 + x)) * 4) as usize;
                let ha = rgba[hat_off + 3];
                if ha > 0 {
                    let a = ha as f32 / 255.0;
                    for c in 0..3 {
                        let fg = rgba[hat_off + c] as f32;
                        let bg = out[dst + c] as f32;
                        out[dst + c] = (fg * a + bg * (1.0 - a)) as u8;
                    }
                    out[dst + 3] = out[dst + 3].max(ha);
                }
            }
        }
    }
    Some(out)
}
