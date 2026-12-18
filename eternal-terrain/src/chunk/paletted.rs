//! Eternal: the atlases' `paletted_permutations` sources (vanilla
//! `PalettedPermutations`): each listed texture recoloured once per
//! permutation, by mapping the palette key's colours to the permutation's
//! palette, as sprite `<texture><separator><permutation>`. Vanilla's trims
//! use it; a server pack can too, for paint variants of one model texture.
//! The generated sprites join the atlas inputs as in-memory PNGs, so the
//! atlas treats them as any other texture.

use eternal_resources::assets::AssetId;
use eternal_resources::{ResourceContent, ResourceId, ResourceManager};
use serde_json::Value;

/// The atlases whose sprites the terrain and item atlas draws from.
const ATLASES: [&str; 2] = ["minecraft:items", "minecraft:blocks"];

/// Every paletted sprite the item and block atlas definitions describe and
/// no pack has a texture of its own for, as `textures/<sprite>.png`.
pub fn sprites(resources: &dyn ResourceManager) -> Vec<(ResourceId, ResourceContent)> {
    let mut out = Vec::new();
    let mut budget = MAX_GENERATED_PIXELS;
    for atlas in ATLASES {
        let Ok(atlas_id) = AssetId::parse(atlas).resource_id("atlases", ".json") else {
            continue;
        };
        let Ok(stack) = resources.get_resource_stack(&atlas_id) else {
            continue;
        };
        for resource in stack {
            let Ok(reader) = resource.content().open() else {
                continue;
            };
            let Ok(definition) = serde_json::from_reader::<_, Value>(reader) else {
                continue;
            };
            let sources = definition.get("sources").and_then(Value::as_array);
            for source in sources.into_iter().flatten() {
                let kind = source.get("type").and_then(Value::as_str).unwrap_or("");
                if kind.trim_start_matches("minecraft:") == "paletted_permutations" {
                    permutations(resources, source, &mut out, &mut budget);
                }
            }
        }
    }
    out
}

/// Eternal: the most pixels all generated sprites may hold together, about
/// 256 MB while they're made. Vanilla's trims make a few hundred thousand; a
/// server pack listing ten thousand textures times ten thousand palettes
/// asked for a hundred million recolourings.
const MAX_GENERATED_PIXELS: u64 = 1 << 26;

fn permutations(
    resources: &dyn ResourceManager,
    source: &Value,
    out: &mut Vec<(ResourceId, ResourceContent)>,
    budget: &mut u64,
) {
    let (Some(textures), Some(palette_key), Some(permutations)) = (
        source.get("textures").and_then(Value::as_array),
        source.get("palette_key").and_then(Value::as_str),
        source.get("permutations").and_then(Value::as_object),
    ) else {
        return;
    };
    let separator = source
        .get("separator")
        .and_then(Value::as_str)
        .unwrap_or("_");
    let Some((key, key_w, key_h)) = load_palette(resources, palette_key) else {
        tracing::warn!("Paletted atlas source: no palette key {palette_key}");
        return;
    };
    // Each palette loaded once, not once per texture.
    let palettes: Vec<(&str, Vec<u8>)> = permutations
        .iter()
        .filter_map(|(suffix, palette)| {
            let palette = palette.as_str()?;
            let Some((value, w, h)) = load_palette(resources, palette) else {
                tracing::warn!("Paletted atlas source: no palette {palette}");
                return None;
            };
            if (w, h) != (key_w, key_h) {
                tracing::warn!(
                    "Paletted atlas source: {palette} differs in size from {palette_key}"
                );
                return None;
            }
            Some((suffix.as_str(), value))
        })
        .collect();
    if palettes.is_empty() {
        return;
    }
    for texture in textures.iter().filter_map(Value::as_str) {
        let texture = AssetId::parse(texture);
        let sprite_id = |suffix: &str| {
            let sprite = format!("textures/{}{separator}{suffix}.png", texture.path);
            ResourceId::from_parts(&texture.namespace, &sprite).ok()
        };
        // The permutations no pack has a texture of its own for.
        let wanted: Vec<(ResourceId, &[u8])> = palettes
            .iter()
            .filter_map(|(suffix, value)| {
                let id = sprite_id(suffix)?;
                (!matches!(resources.get_resource(&id), Ok(Some(_))))
                    .then_some((id, value.as_slice()))
            })
            .collect();
        if wanted.is_empty() {
            continue;
        }
        // The base texture decoded once for all its permutations.
        let Some((base, bw, bh)) = texture
            .resource_id("textures", ".png")
            .ok()
            .and_then(|base| load(resources, &base))
        else {
            continue;
        };
        for (id, value) in wanted {
            let pixels = u64::from(bw) * u64::from(bh);
            if pixels > *budget {
                tracing::warn!(
                    "Paletted atlas source: past the limit of {MAX_GENERATED_PIXELS} \
                     generated pixels; the rest of {palette_key}'s sprites are left out"
                );
                *budget = 0;
                return;
            }
            *budget -= pixels;
            let recoloured = apply_palette(base.clone(), &key, value);
            if let Some(png) = encode_png(&recoloured, bw, bh) {
                out.push((id.clone(), ResourceContent::from_bytes(id, png)));
            }
        }
    }
}

/// A palette by id: under `textures/palettes/` as 26.x resolves it, else
/// under `textures/`, as older packs (and their `palettes/...` ids) do.
pub fn load_palette(resources: &dyn ResourceManager, palette: &str) -> Option<(Vec<u8>, u32, u32)> {
    let id = AssetId::parse(palette);
    [
        format!("textures/palettes/{}.png", id.path),
        format!("textures/{}.png", id.path),
    ]
    .iter()
    .filter_map(|path| ResourceId::from_parts(&id.namespace, path).ok())
    .find_map(|id| load(resources, &id))
}

fn load(resources: &dyn ResourceManager, id: &ResourceId) -> Option<(Vec<u8>, u32, u32)> {
    let resource = resources.get_resource(id).ok()??;
    // Checked against the GPU's texture size before decoding, as the
    // atlas's own sprites are: these join the same atlas.
    eternal_resources::png::load_resource_png(resource.content())
}

fn encode_png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(out)
}

/// Recolours `base`: each pixel whose colour is in the `key` palette takes the
/// `value` palette's colour at the same position (vanilla
/// `PalettedPermutations`), keeping its own alpha times the new one.
pub fn apply_palette(mut base: Vec<u8>, key: &[u8], value: &[u8]) -> Vec<u8> {
    let mut palette = std::collections::HashMap::<[u8; 3], [u8; 4]>::new();
    for (key, value) in key.as_chunks::<4>().0.iter().zip(value.as_chunks::<4>().0) {
        if key[3] == 0 {
            continue;
        }
        palette.insert(
            [key[0], key[1], key[2]],
            [value[0], value[1], value[2], value[3]],
        );
    }
    for pixel in base.as_chunks_mut::<4>().0 {
        if pixel[3] == 0 {
            continue;
        }
        if let Some(mapped) = palette.get(&[pixel[0], pixel[1], pixel[2]]) {
            let alpha = (u16::from(pixel[3]) * u16::from(mapped[3]) / 255) as u8;
            pixel[0] = mapped[0];
            pixel[1] = mapped[1];
            pixel[2] = mapped[2];
            pixel[3] = alpha;
        }
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_generated_sprite_round_trips_through_png() {
        let pixels: Vec<u8> = (0..4 * 3 * 2).map(|i| i as u8 * 9).collect();
        let png = encode_png(&pixels, 3, 2).unwrap();
        let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (3, 2));
        assert_eq!(&buf[..pixels.len()], &pixels[..]);
    }
}
