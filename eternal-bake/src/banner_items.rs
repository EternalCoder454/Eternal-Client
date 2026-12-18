//! Eternal: banner and shield items with `banner_patterns`, as vanilla
//! `BannerSpecialRenderer` and `ShieldSpecialRenderer` draw them through
//! `BannerRenderer.submitPatterns`: each pattern layer is the cloth (or the
//! shield's plate) again in the pattern's texture, tinted its dye, over the
//! base.
//!
//! A stack with patterns resolves to a variant mesh named
//! `<plain mesh>#bp<layers>`, built from the plain mesh when first asked for,
//! as decorated pots' sides are. Its dyes extend the plain mesh's tint
//! palette, one entry per layer.
// TODO: a server's own patterns and `asset_id`s, which item drawing has no
// registries to read; a holder id takes the built-in pattern of that
// position (its default asset), and an inline pattern is skipped. Gradient
// patterns' soft edges are cut out rather than blended.

use std::sync::LazyLock;

use eternal_world::block::entity_kinds::{DYE_COLOR_NAMES, dye_color_tint};
use pomme_item::ItemStackData;
use pomme_registry::builtin::{DataComponentKind, ItemKind};
use pomme_registry::data::BannerPatternKindKey;

use crate::model::{BakedModel, TextureId, TintIndex};

/// Marks a mesh name as a pattern variant.
const VARIANT: &str = "#bp";
/// `BannerRenderer.submitPatterns`'s first layer on a shield, the base dye.
const BASE_PATTERN: &str = "base";
/// `Sheets.SHIELD_BASE`, the plate under patterns.
const SHIELD_BASE: &str = "entity/shield/shield_base";
const BANNER_CLOTH: &str = "entity/banner/base";
/// The shield's plate is the first of its model's two boxes.
const SHIELD_PLATE_QUADS: usize = 6;
/// Vanilla `BannerPatternLayers` holds at most this many on an item.
const MAX_LAYERS: usize = 16;

/// The pattern variant `stack` draws with, if it has patterns (or, for a
/// shield, a base colour) on the special mesh `model`.
pub fn variant_key(model: &str, stack: &ItemStackData) -> Option<String> {
    let shield = stack.kind == ItemKind::Shield;
    let base_color = stack
        .component_patch
        .get(DataComponentKind::BaseColor)
        .and_then(|mut bytes| read_varint(&mut bytes))
        .and_then(|dye| u8::try_from(dye).ok());
    let layers = stack
        .component_patch
        .get(DataComponentKind::BannerPatterns)
        .map(read_layers)
        .unwrap_or_default();
    if layers.is_empty() && !(shield && base_color.is_some()) {
        return None;
    }
    let mut key = format!("{model}{VARIANT}");
    // `ShieldSpecialRenderer`: the base dye, white without one, under the
    // patterns.
    let shield_base = shield.then(|| (BASE_PATTERN.to_owned(), base_color.unwrap_or(0)));
    for (i, (pattern, dye)) in shield_base.into_iter().chain(layers).enumerate() {
        if i > 0 {
            key.push(',');
        }
        key.push_str(&format!("{pattern}={dye}"));
    }
    Some(key)
}

/// The plain mesh a pattern variant is of.
pub fn variant_base(name: &str) -> &str {
    name.split_once(VARIANT).map_or(name, |(base, _)| base)
}

/// The variant `key`'s dyes, after the plain mesh's own palette.
pub fn variant_palette(key: &str) -> Vec<u32> {
    parse_layers(key)
        .map(|(_, dye)| {
            let [r, g, b, _] = dye_color_tint(dye);
            let [r, g, b] = [r, g, b].map(|c| (c * 255.0).round() as u32);
            0xFF00_0000 | r << 16 | g << 8 | b
        })
        .collect()
}

/// The plain mesh with the variant `key`'s layers: the shield's plate, or
/// the banner's cloth, again in each pattern's texture, tinted from
/// `palette_len` (the plain palette's length) on.
pub fn variant_model(plain: &BakedModel, key: &str, palette_len: u32) -> Option<BakedModel> {
    let cloth: Vec<_> = plain
        .quads
        .iter()
        .filter(|quad| quad.texture.name() == BANNER_CLOTH)
        .cloned()
        .collect();
    let (surface, folder, mut model) = if cloth.is_empty() {
        let mut model = plain.clone();
        let plate = model.quads.get_mut(..SHIELD_PLATE_QUADS)?;
        let surface = plate.to_vec();
        for quad in plate {
            quad.texture = TextureId::intern(SHIELD_BASE);
        }
        (surface, "entity/shield", model)
    } else {
        (cloth, "entity/banner", plain.clone())
    };
    for (i, (pattern, _)) in parse_layers(key).enumerate() {
        let texture = TextureId::intern(&format!("{folder}/{pattern}"));
        model.quads.extend(surface.iter().map(|quad| {
            let mut quad = quad.clone();
            quad.texture = texture;
            quad.tint_index = TintIndex::new(Some(palette_len + i as u32));
            quad
        }));
    }
    Some(model)
}

/// Every pattern texture a banner or shield item may take.
pub static PATTERN_TEXTURES: LazyLock<Vec<String>> = LazyLock::new(|| {
    let patterns = BannerPatternKindKey::ALL.iter().map(|p| {
        let ident = pomme_registry::DataRegistryKey::into_ident(p.clone());
        ident.path().to_owned()
    });
    patterns
        .flat_map(|path| {
            [
                format!("entity/banner/{path}"),
                format!("entity/shield/{path}"),
            ]
        })
        .chain([SHIELD_BASE.to_owned()])
        .collect()
});

fn parse_layers(key: &str) -> impl Iterator<Item = (&str, u8)> {
    key.split_once(VARIANT)
        .map_or("", |(_, layers)| layers)
        .split(',')
        .filter_map(|layer| {
            let (pattern, dye) = layer.split_once('=')?;
            Some((pattern, dye.parse().ok()?))
        })
}

/// `BannerPatternLayers.STREAM_CODEC`: each layer a pattern holder and a dye,
/// as the built-in pattern's path. Only vanilla's own patterns draw.
fn read_layers(mut bytes: &[u8]) -> Vec<(String, u8)> {
    let Some(count) = read_varint(&mut bytes) else {
        return Vec::new();
    };
    let mut layers = Vec::new();
    for _ in 0..count {
        let Some(holder) = read_varint(&mut bytes) else {
            break;
        };
        let pattern = match holder.checked_sub(1) {
            Some(id) => BannerPatternKindKey::ALL.get(id as usize).map(|p| {
                let ident = pomme_registry::DataRegistryKey::into_ident(p.clone());
                ident.path().to_owned()
            }),
            None => {
                // An inline pattern: its asset id and translation key.
                let asset = read_string(&mut bytes);
                let _translation = read_string(&mut bytes);
                asset.and_then(|asset| {
                    asset
                        .strip_prefix("minecraft:")
                        .filter(|path| !path.contains(':'))
                        .map(str::to_owned)
                })
            }
        };
        let Some(dye) = read_varint(&mut bytes) else {
            break;
        };
        if let Some(pattern) = pattern
            && (dye as usize) < DYE_COLOR_NAMES.len()
        {
            layers.push((pattern, dye as u8));
        }
    }
    layers.truncate(MAX_LAYERS);
    layers
}

fn read_varint(bytes: &mut &[u8]) -> Option<u32> {
    let mut value = 0u32;
    for shift in (0..35).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn read_string(bytes: &mut &[u8]) -> Option<String> {
    let len = read_varint(bytes)? as usize;
    let (text, rest) = bytes.split_at_checked(len)?;
    *bytes = rest;
    String::from_utf8(text.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(value: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut v = value;
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(byte);
                return out;
            }
            out.push(byte | 0x80);
        }
    }

    #[test]
    fn reads_layers_and_round_trips_the_key() {
        // Two layers: the 5th built-in pattern in dye 14, then an inline
        // `minecraft:globe` in dye 3.
        let mut bytes = varint(2);
        bytes.extend(varint(5));
        bytes.extend(varint(14));
        bytes.extend(varint(0));
        for text in ["minecraft:globe", "block.minecraft.banner.globe"] {
            bytes.extend(varint(text.len() as u32));
            bytes.extend(text.as_bytes());
        }
        bytes.extend(varint(3));
        let layers = read_layers(&bytes);
        let fifth =
            pomme_registry::DataRegistryKey::into_ident(BannerPatternKindKey::ALL[4].clone());
        assert_eq!(
            layers,
            vec![(fifth.path().to_owned(), 14), ("globe".to_owned(), 3)]
        );
        let key = format!("white_banner{VARIANT}{}=14,globe=3", fifth.path());
        assert_eq!(variant_base(&key), "white_banner");
        assert_eq!(variant_palette(&key).len(), 2);
        assert_eq!(variant_palette(&key)[0] & 0xFF00_0000, 0xFF00_0000);
    }
}
