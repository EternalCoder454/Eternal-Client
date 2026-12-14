//! A sprite atlas that records what each tile stands for instead of holding
//! pixels.
//!
//! GPUI asks the atlas for a tile before painting a glyph or an image. Glyph
//! keys name a Minecraft character ([`crate::text`]); image keys name a game
//! texture registered with [`crate::sprites`]. The scene converter looks the
//! tile up again to tell the host what to draw.

use std::borrow::Cow;
use std::collections::HashMap;

use anyhow::Result;
use gpui::{
    AtlasKey, AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, DevicePixels, PlatformAtlas,
    Size, TileId, point, size,
};
use parking_lot::Mutex;

use crate::text::FontStyle;

/// What a tile draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TileUse {
    Glyph {
        ch: char,
        style: FontStyle,
    },
    Sprite(u32),
    /// An SVG or a decoded image: not drawn by the game.
    Unsupported,
}

#[derive(Default)]
struct Inner {
    tiles: HashMap<AtlasKey, AtlasTile>,
    uses: HashMap<u32, TileUse>,
    next: u32,
    invalidated: bool,
}

#[derive(Default)]
pub(crate) struct EmbedAtlas(Mutex<Inner>);

impl EmbedAtlas {
    pub(crate) fn tile_use(&self, tile: &AtlasTile) -> TileUse {
        self.0
            .lock()
            .uses
            .get(&tile.tile_id.0)
            .copied()
            .unwrap_or(TileUse::Unsupported)
    }
}

impl PlatformAtlas for EmbedAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        let mut inner = self.0.lock();
        if let Some(tile) = inner.tiles.get(&key) {
            return Ok(Some(*tile));
        }
        let (kind, tile_use, tile_size) = match &key {
            AtlasKey::Glyph(params) => {
                let tile_use = TileUse::Glyph {
                    ch: char::from_u32(params.glyph_id.0).unwrap_or('?'),
                    style: FontStyle::from_id(params.font_id),
                };
                // GPUI sizes the sprite by its tile: the "raster" is just the
                // glyph's cell, with no pixels.
                drop(inner);
                let built = build()?;
                inner = self.0.lock();
                let Some((tile_size, _)) = built else {
                    return Ok(None);
                };
                (AtlasTextureKind::Monochrome, tile_use, tile_size)
            }
            AtlasKey::Image(params) => match crate::sprites::tag(params.image_id) {
                Some(tag) => (
                    AtlasTextureKind::Polychrome,
                    TileUse::Sprite(tag),
                    size(DevicePixels(1), DevicePixels(1)),
                ),
                None => {
                    drop(inner);
                    let built = build()?;
                    inner = self.0.lock();
                    let Some((tile_size, _)) = built else {
                        return Ok(None);
                    };
                    (
                        AtlasTextureKind::Polychrome,
                        TileUse::Unsupported,
                        tile_size,
                    )
                }
            },
            AtlasKey::Svg(_) => (
                AtlasTextureKind::Monochrome,
                TileUse::Unsupported,
                size(DevicePixels(1), DevicePixels(1)),
            ),
        };
        inner.next += 1;
        let id = inner.next;
        let tile = AtlasTile {
            texture_id: AtlasTextureId { index: 0, kind },
            tile_id: TileId(id),
            padding: 0,
            bounds: Bounds {
                origin: point(DevicePixels(0), DevicePixels(0)),
                size: tile_size,
            },
        };
        inner.uses.insert(id, tile_use);
        inner.tiles.insert(key, tile);
        Ok(Some(tile))
    }

    fn remove(&self, key: &AtlasKey) {
        let mut inner = self.0.lock();
        if let Some(tile) = inner.tiles.remove(key) {
            inner.uses.remove(&tile.tile_id.0);
            inner.invalidated |= matches!(key, AtlasKey::Glyph(_));
        }
    }

    fn remove_where(&self, predicate: &mut dyn FnMut(&AtlasKey) -> bool) {
        let mut inner = self.0.lock();
        let gone: Vec<AtlasKey> = inner
            .tiles
            .keys()
            .filter(|key| predicate(key))
            .cloned()
            .collect();
        for key in gone {
            if let Some(tile) = inner.tiles.remove(&key) {
                inner.uses.remove(&tile.tile_id.0);
                inner.invalidated |= matches!(key, AtlasKey::Glyph(_));
            }
        }
    }

    fn texture_bytes(&self, _texture_id: AtlasTextureId) -> usize {
        0
    }

    fn take_glyphs_invalidated(&self) -> bool {
        std::mem::take(&mut self.0.lock().invalidated)
    }
}
