//! Eternal: sky and fog colours for servers whose registries set none.
//!
//! In 26.x the sky and fog colours are environment attributes on the
//! dimension type and the biomes, and an attribute nobody sets reads as its
//! default, which for the sky is black. Servers older than that, translated up
//! to 26.4 by a proxy, can send biomes with no colour attributes at all: the
//! colours stay in the pre-26 `effects` compound, or aren't sent. Older
//! clients drew those biomes with `effects.sky_color` and `effects.fog_color`,
//! and the overworld's builder gave every biome a sky from its temperature.
//! This fills those in as biome attributes, and only for an attribute that
//! neither the dimension type nor any biome sets, so a 26.x server's data is
//! never changed.

use simdnbt::owned::NbtCompound;

/// The attributes this fills, with the legacy `effects` key and the colour
/// used when that key is missing too.
const FILLED: [(&str, &str, Fallback); 3] = [
    (
        "minecraft:visual/sky_color",
        "sky_color",
        Fallback::FromTemperature,
    ),
    (
        "minecraft:visual/fog_color",
        "fog_color",
        Fallback::Fixed(0xC0D8FF),
    ),
    (
        "minecraft:visual/water_fog_color",
        "water_fog_color",
        Fallback::Fixed(0x050533),
    ),
];

#[derive(Clone, Copy)]
enum Fallback {
    /// The pre-26 overworld sky for the biome's temperature.
    FromTemperature,
    Fixed(i32),
}

/// Each biome's attributes with the missing colours added; `None` when
/// nothing needs adding (the caller then reads the biomes' own attributes).
/// `dimension` is the dimension type's attribute map; only dimensions with a
/// sky get a filled sky colour.
pub(super) fn fill<'a>(
    dimension: Option<&NbtCompound>,
    biomes: impl Iterator<Item = &'a NbtCompound> + Clone,
    has_skylight: bool,
) -> Option<Vec<NbtCompound>> {
    // What a server's biome carries, for diagnosing a black sky.
    if let Some(first) = biomes.clone().next() {
        let keys = |c: Option<&NbtCompound>| {
            c.map(|c| {
                c.keys()
                    .map(|k| k.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default()
        };
        tracing::info!(
            "First biome: keys [{}], attributes [{}], effects [{}]",
            keys(Some(first)),
            keys(first.compound("attributes")),
            keys(first.compound("effects")),
        );
    }
    let missing: Vec<_> = FILLED
        .iter()
        .filter(|(id, _, fallback)| {
            let sets = |map: Option<&NbtCompound>| map.is_some_and(|map| map.get(id).is_some());
            let sky_only = matches!(fallback, Fallback::FromTemperature);
            (has_skylight || !sky_only)
                && !sets(dimension)
                && !biomes
                    .clone()
                    .any(|biome| sets(biome.compound("attributes")))
        })
        .collect();
    if missing.is_empty() {
        return None;
    }
    tracing::info!(
        "No sky or fog colour attributes from the server; using the biomes' legacy colours for {}",
        missing
            .iter()
            .map(|(id, ..)| *id)
            .collect::<Vec<_>>()
            .join(", ")
    );
    Some(
        biomes
            .map(|biome| {
                let mut attributes = biome.compound("attributes").cloned().unwrap_or_default();
                let effects = biome.compound("effects");
                for &&(id, key, fallback) in &missing {
                    let legacy = effects.and_then(|e| e.int(key));
                    let color = legacy.unwrap_or_else(|| match fallback {
                        Fallback::FromTemperature => {
                            sky_for_temperature(biome.float("temperature").unwrap_or(0.8))
                        }
                        Fallback::Fixed(color) => color,
                    });
                    attributes.insert(id, color);
                }
                attributes
            })
            .collect(),
    )
}

/// The pre-26 overworld biome sky: hue, saturation and value from the
/// temperature (a third of it, clamped to ±1), full brightness.
fn sky_for_temperature(temperature: f32) -> i32 {
    let t = (temperature / 3.0).clamp(-1.0, 1.0);
    hsv_to_rgb(0.622_222_24 - t * 0.05, 0.5 + t * 0.1, 1.0)
}

/// HSV in 0..1 to a packed `0xRRGGBB`.
fn hsv_to_rgb(hue: f32, saturation: f32, value: f32) -> i32 {
    let sector = ((hue * 6.0) as i32).rem_euclid(6);
    let f = hue * 6.0 - (hue * 6.0).floor();
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - f * saturation);
    let t = value * (1.0 - (1.0 - f) * saturation);
    let (r, g, b) = match sector {
        0 => (value, t, p),
        1 => (q, value, p),
        2 => (p, value, t),
        3 => (p, q, value),
        4 => (t, p, value),
        _ => (value, p, q),
    };
    let channel = |c: f32| ((c * 255.0) as i32).clamp(0, 255);
    (channel(r) << 16) | (channel(g) << 8) | channel(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn biome(temperature: f32, effects: &[(&str, i32)], attributes: &[(&str, i32)]) -> NbtCompound {
        let mut biome = NbtCompound::new();
        biome.insert("temperature", temperature);
        let mut e = NbtCompound::new();
        for &(k, v) in effects {
            e.insert(k, v);
        }
        biome.insert("effects", e);
        if !attributes.is_empty() {
            let mut a = NbtCompound::new();
            for &(k, v) in attributes {
                a.insert(k, v);
            }
            biome.insert("attributes", a);
        }
        biome
    }

    /// Plains (0.8) had sky 7907327 (0x78A7FF) before 26.
    #[test]
    fn plains_gets_the_old_plains_sky() {
        assert_eq!(sky_for_temperature(0.8), 0x78A7FF);
    }

    #[test]
    fn a_legacy_effects_colour_wins_over_the_temperature() {
        let biomes = [biome(0.8, &[("sky_color", 0x123456)], &[])];
        let filled = fill(None, biomes.iter(), true).unwrap();
        assert_eq!(filled[0].int("minecraft:visual/sky_color"), Some(0x123456));
        assert_eq!(filled[0].int("minecraft:visual/fog_color"), Some(0xC0D8FF));
    }

    #[test]
    fn a_26_server_that_sets_the_colours_is_left_alone() {
        let biomes = [
            biome(
                0.8,
                &[],
                &[
                    ("minecraft:visual/sky_color", 1),
                    ("minecraft:visual/fog_color", 2),
                    ("minecraft:visual/water_fog_color", 3),
                ],
            ),
            biome(0.5, &[], &[]),
        ];
        assert!(fill(None, biomes.iter(), true).is_none());
    }

    #[test]
    fn a_dimension_without_a_sky_gets_no_sky_colour() {
        let biomes = [biome(2.0, &[], &[])];
        let filled = fill(None, biomes.iter(), false).unwrap();
        assert_eq!(filled[0].int("minecraft:visual/sky_color"), None);
        assert_eq!(filled[0].int("minecraft:visual/fog_color"), Some(0xC0D8FF));
    }
}
