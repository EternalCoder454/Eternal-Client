#![allow(dead_code)] // Eternal: classes the later waves read.
//! Eternal: the native shader's built-in block to material table. It feeds
//! `PackVertex::entity` through the same `PackBlockIds` path the mesher uses
//! for zip packs, so a block's material is read from its vertex.
//!
//! A material is `class | flags << 8`. Bits 0-7 are the class (see the
//! constants), bits 8-15 flags. The mesher stores `((material + 1) << 1) |
//! fluid`; a block the table doesn't name stores 0, which reads as class 0
//! (matte, no flags). `native_common.glsl` mirrors these numbers.

use std::fmt::Write;
use std::sync::{Arc, LazyLock};

use crate::shaderpack::block_ids::BlockIds;

pub const MATTE: u32 = 0;
pub const LEAVES: u32 = 1;
pub const PLANT: u32 = 2;
pub const WATER: u32 = 3;
pub const ICE: u32 = 4;
pub const SNOW: u32 = 5;
pub const METAL: u32 = 6;
pub const GLASS: u32 = 7;
pub const GLOWING_ORE: u32 = 8;
pub const EMISSIVE_WARM: u32 = 9;
pub const EMISSIVE_CYAN: u32 = 10;
pub const EMISSIVE_PURPLE: u32 = 11;
pub const EMISSIVE_RED: u32 = 12;

/// Flag bits, as stored shifted left by 8.
pub const FLAG_FULL_BRIGHT: u32 = 1 << 8;
pub const FLAG_WAVE_TOP_ONLY: u32 = 1 << 9;
pub const FLAG_WAVE_ALL: u32 = 1 << 10;
pub const FLAG_WETTABLE: u32 = 1 << 11;
pub const FLAG_REFLECTIVE: u32 = 1 << 12;

const COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

const WOODS: [&str; 11] = [
    "oak",
    "birch",
    "spruce",
    "jungle",
    "acacia",
    "dark_oak",
    "mangrove",
    "cherry",
    "pale_oak",
    "azalea",
    "flowering_azalea",
];

/// The class of a material, as the shaders read it.
pub fn class_of(material: u32) -> u32 {
    material & 0xff
}

/// A material back from a vertex's packed `entity` (and whether it was a
/// fluid quad).
pub fn from_entity(entity: u32) -> (u32, bool) {
    let id = entity >> 1;
    (id.saturating_sub(1), entity & 1 == 1)
}

/// The `block.properties` text of the table: one line per material.
fn table_text() -> String {
    let mut lines: Vec<(u32, Vec<String>)> = Vec::new();
    let mut add = |material: u32, names: Vec<String>| lines.push((material, names));
    let list = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();

    add(
        LEAVES,
        WOODS
            .iter()
            .map(|w| format!("{w}_leaves"))
            .chain(["%minecraft:leaves".to_owned(), "vine".to_owned()])
            .collect(),
    );
    add(
        PLANT,
        list(&[
            "short_grass",
            "tall_grass",
            "fern",
            "large_fern",
            "dandelion",
            "poppy",
            "blue_orchid",
            "allium",
            "azure_bluet",
            "red_tulip",
            "orange_tulip",
            "white_tulip",
            "pink_tulip",
            "oxeye_daisy",
            "cornflower",
            "lily_of_the_valley",
            "sunflower",
            "lilac",
            "rose_bush",
            "peony",
            "wheat",
            "carrots",
            "potatoes",
            "beetroots",
            "sweet_berry_bush",
            "dead_bush",
            "%minecraft:flowers",
            "%minecraft:crops",
        ]),
    );
    add(WATER, list(&["water"]));
    add(ICE, list(&["ice", "packed_ice", "blue_ice", "frosted_ice"]));
    add(SNOW, list(&["snow", "snow_block", "powder_snow"]));
    add(
        METAL | FLAG_REFLECTIVE,
        list(&[
            "iron_block",
            "gold_block",
            "diamond_block",
            "emerald_block",
            "netherite_block",
            "copper_block",
            "lapis_block",
        ]),
    );
    add(
        GLASS,
        COLORS
            .iter()
            .flat_map(|c| {
                [
                    format!("{c}_stained_glass"),
                    format!("{c}_stained_glass_pane"),
                ]
            })
            .chain(list(&["glass", "glass_pane", "tinted_glass"]))
            .collect(),
    );
    add(
        GLOWING_ORE,
        list(&[
            "coal_ore",
            "iron_ore",
            "copper_ore",
            "gold_ore",
            "redstone_ore",
            "emerald_ore",
            "lapis_ore",
            "diamond_ore",
            "deepslate_coal_ore",
            "deepslate_iron_ore",
            "deepslate_copper_ore",
            "deepslate_gold_ore",
            "deepslate_redstone_ore",
            "deepslate_emerald_ore",
            "deepslate_lapis_ore",
            "deepslate_diamond_ore",
            "nether_gold_ore",
            "nether_quartz_ore",
        ]),
    );
    add(
        EMISSIVE_WARM | FLAG_FULL_BRIGHT,
        list(&[
            "torch",
            "wall_torch",
            "lantern",
            "glowstone",
            "shroomlight",
            "jack_o_lantern",
            "lava",
            "magma_block",
            "fire",
            "campfire:lit=true",
            "furnace:lit=true",
            "blast_furnace:lit=true",
            "smoker:lit=true",
            "redstone_lamp:lit=true",
            "candle:lit=true",
            "ochre_froglight",
            "copper_torch",
        ]),
    );
    add(
        EMISSIVE_CYAN | FLAG_FULL_BRIGHT,
        list(&[
            "soul_torch",
            "soul_wall_torch",
            "soul_lantern",
            "soul_fire",
            "soul_campfire:lit=true",
            "sea_lantern",
            "verdant_froglight",
        ]),
    );
    add(
        EMISSIVE_PURPLE | FLAG_FULL_BRIGHT,
        list(&["crying_obsidian", "nether_portal", "pearlescent_froglight"]),
    );
    add(
        EMISSIVE_RED | FLAG_FULL_BRIGHT,
        list(&["redstone_torch", "redstone_wall_torch", "redstone_block"]),
    );

    let mut text = String::new();
    for (material, names) in lines {
        let _ = writeln!(text, "block.{material}={}", names.join(" "));
    }
    text
}

/// The table every native-shader mesh is built with; one `Arc`, so the
/// mesher can tell when it changes.
pub fn block_ids() -> Arc<BlockIds> {
    static IDS: LazyLock<Arc<BlockIds>> =
        LazyLock::new(|| Arc::new(BlockIds::parse(&table_text())));
    Arc::clone(&IDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_round_trips_a_material() {
        for material in [
            MATTE | FLAG_FULL_BRIGHT,
            LEAVES,
            EMISSIVE_WARM | FLAG_FULL_BRIGHT,
        ] {
            let entity = ((material + 1) << 1) | 1;
            assert_eq!(from_entity(entity), (material, true));
        }
        // A block the table doesn't name is matte.
        assert_eq!(from_entity(0), (0, false));
    }

    #[test]
    fn the_table_names_every_class_once() {
        let text = table_text();
        for class in [LEAVES, PLANT, WATER, ICE, SNOW, METAL, GLASS, GLOWING_ORE] {
            assert!(
                text.lines().any(|l| l
                    .strip_prefix("block.")
                    .and_then(|r| r.split('=').next())
                    .and_then(|m| m.parse::<u32>().ok())
                    .is_some_and(|m| class_of(m) == class)),
                "class {class} missing"
            );
        }
        assert!(Arc::ptr_eq(&block_ids(), &block_ids()));
    }
}
