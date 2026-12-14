//! Eternal: Better Grass, built in (the LambdaBetterGrass mod's job on
//! Fabric, with OptiFine's `bettergrass.properties` format for packs).
//!
//! - Better grass: on grass, mycelium, podzol, dirt paths and nylium a side
//!   face shows the block's top texture (tinted like the top) where the block
//!   diagonally below on that side is the same block (Fancy), or on every side
//!   (Fast). Snowy grass sides turn to snow where the block beside is snow.
//! - Better snow: a plant with a snow layer or snow block beside it gets a
//!   snow-layer quad under it.
//!
//! The mesher substitutes the texture per face. What a texture is, and what a
//! block state is, are worked out when the atlas is built ([`resolve`]) and,
//! per block-state table, the first time a chunk meshes; per face it is
//! table lookups and a neighbour read.
//!
//! [`resolve`]: BetterGrassTable::resolve

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use pomme_block::BlockState;

use crate::renderer::chunk::atlas::AtlasRegion;
use crate::resources::managers::ResourceManager;
use crate::world::block::BlockStateTable;
use crate::world::block::model::{Direction, TextureId};
use crate::world::block::render_assets::{BlockRenderView, Tint};

pub const OFF: u8 = 0;
pub const FAST: u8 = 1;
pub const FANCY: u8 = 2;

static MODE: AtomicU8 = AtomicU8::new(FANCY);

/// Video Settings' Better Grass: [`OFF`], [`FAST`] or [`FANCY`].
pub fn mode() -> u8 {
    MODE.load(Ordering::Relaxed)
}

/// Sets Better Grass; true when it changed, so every column meshes again.
pub fn set_mode(mode: u8) -> bool {
    let mode = mode.min(FANCY);
    MODE.swap(mode, Ordering::Relaxed) != mode
}

/// The blocks, by `kind` (0 is none).
const KINDS: [Kind; 6] = [
    Kind::new(
        "grass",
        "grass_block",
        "grass_block_top",
        "grass_block_side",
        true,
    ),
    Kind::new(
        "mycelium",
        "mycelium",
        "mycelium_top",
        "mycelium_side",
        false,
    ),
    Kind::new("podzol", "podzol", "podzol_top", "podzol_side", false),
    Kind::new(
        "dirt_path",
        "dirt_path",
        "dirt_path_top",
        "dirt_path_side",
        false,
    ),
    Kind::new(
        "crimson_nylium",
        "crimson_nylium",
        "crimson_nylium",
        "crimson_nylium_side",
        false,
    ),
    Kind::new(
        "warped_nylium",
        "warped_nylium",
        "warped_nylium",
        "warped_nylium_side",
        false,
    ),
];

const GRASS_OVERLAY: &str = "grass_block_side_overlay";
/// The side every snowy grass-like block's model draws.
const SNOW_SIDE: &str = "grass_block_snow";
const SNOW: &str = "snow";

struct Kind {
    /// The `bettergrass.properties` key.
    key: &'static str,
    block: &'static str,
    top: &'static str,
    side: &'static str,
    tinted: bool,
}

impl Kind {
    const fn new(
        key: &'static str,
        block: &'static str,
        top: &'static str,
        side: &'static str,
        tinted: bool,
    ) -> Self {
        Self {
            key,
            block,
            top,
            side,
            tinted,
        }
    }
}

// Per block state, in one byte.
const KIND_MASK: u8 = 0x07;
/// A `snowy=true` grass-like block.
const SNOWY: u8 = 0x08;
/// A plant better snow lays a snow layer under.
const PLANT: u8 = 0x10;
/// A snow layer or snow block.
const SNOW_SOURCE: u8 = 0x20;

// Per texture: `kind << 2 | role`.
const ROLE_SIDE: u8 = 1;
const ROLE_OVERLAY: u8 = 2;
const ROLE_SNOW_SIDE: u8 = 3;

/// What the mesher does with one quad.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Face {
    Keep,
    /// The quad is covered by another's replacement.
    Skip,
    Replace(AtlasRegion, Tint),
}

/// A pack's `bettergrass.properties`.
#[derive(Debug, PartialEq)]
pub(crate) struct Props {
    /// Per kind (index 0 unused), `true` unless the pack turns it off.
    pub kinds: [bool; 7],
    pub grass_snow: bool,
    /// `texture.*` values, as the pack wrote them.
    pub textures: HashMap<String, String>,
}

impl Default for Props {
    fn default() -> Self {
        Self {
            kinds: [true; 7],
            grass_snow: true,
            textures: HashMap::new(),
        }
    }
}

impl Props {
    pub(crate) fn parse(text: &str) -> Self {
        let mut props = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            if let Some(name) = key.strip_prefix("texture.") {
                props.textures.insert(name.to_string(), value.to_string());
            } else if key == "grass.snow" {
                props.grass_snow = value.eq_ignore_ascii_case("true");
            } else if let Some(i) = KINDS.iter().position(|k| k.key == key) {
                props.kinds[i + 1] = value.eq_ignore_ascii_case("true");
            }
        }
        props
    }
}

/// An atlas key from a pack's texture value: `block/x`, `minecraft:block/x`
/// and `textures/block/x.png` all name `x`.
pub(crate) fn texture_key(value: &str) -> &str {
    let value = value.trim();
    let value = value.strip_prefix("minecraft:").unwrap_or(value);
    let value = value.strip_prefix("textures/").unwrap_or(value);
    let value = value.strip_suffix(".png").unwrap_or(value);
    value.strip_prefix("block/").unwrap_or(value)
}

#[derive(Clone, Copy)]
struct KindInfo {
    enabled: bool,
    top: Option<AtlasRegion>,
}

/// The packs' `bettergrass.properties` text, read on the application thread.
#[derive(Default)]
pub(crate) struct BetterGrassInputs {
    text: Option<String>,
}

impl BetterGrassInputs {
    pub(crate) fn prepare(resources: &dyn ResourceManager) -> Self {
        for root in ["optifine", "mcpatcher"] {
            let wanted = format!("{root}/bettergrass.properties");
            let Ok(listed) = resources.list_resources(root, &|id| id.path() == wanted) else {
                continue;
            };
            for (_, resource) in listed {
                if let Ok(bytes) = resource.content().read_bytes(1 << 16) {
                    return Self {
                        text: Some(String::from_utf8_lossy(&bytes).into_owned()),
                    };
                }
            }
        }
        Self::default()
    }
}

/// More version tables than there are.
const MAX_SLOTS: usize = 64;

/// The mesher's view of Better Grass for the loaded resources.
pub struct BetterGrassTable {
    kinds: [KindInfo; 7],
    snow: Option<AtlasRegion>,
    snow_side: Option<AtlasRegion>,
    /// Per `TextureId` index: `kind << 2 | role`, 0 for none.
    roles: Vec<u8>,
    /// Per block-state table slot, built on first use.
    slots: Box<[OnceLock<Box<[u8]>>]>,
}

impl Default for BetterGrassTable {
    /// Inert: no texture has a role.
    fn default() -> Self {
        Self::from_parts(
            [KindInfo {
                enabled: false,
                top: None,
            }; 7],
            None,
            None,
            Vec::new(),
        )
    }
}

impl BetterGrassTable {
    fn from_parts(
        kinds: [KindInfo; 7],
        snow: Option<AtlasRegion>,
        snow_side: Option<AtlasRegion>,
        roles: Vec<u8>,
    ) -> Self {
        Self {
            kinds,
            snow,
            snow_side,
            roles,
            slots: (0..MAX_SLOTS).map(|_| OnceLock::new()).collect(),
        }
    }

    /// Resolves the pack's file (or the defaults) against the packed atlas.
    pub(crate) fn resolve(
        inputs: &BetterGrassInputs,
        region: &dyn Fn(&str) -> Option<AtlasRegion>,
    ) -> Self {
        let props = inputs.text.as_deref().map(Props::parse).unwrap_or_default();
        Self::from_props(&props, region, &TextureId::all_names())
    }

    pub(crate) fn from_props(
        props: &Props,
        region: &dyn Fn(&str) -> Option<AtlasRegion>,
        texture_names: &[&str],
    ) -> Self {
        let pick = |key: &str, default: &str| {
            props
                .textures
                .get(key)
                .and_then(|v| region(texture_key(v)))
                .or_else(|| region(default))
        };
        let mut kinds = [KindInfo {
            enabled: false,
            top: None,
        }; 7];
        for (i, kind) in KINDS.iter().enumerate() {
            kinds[i + 1] = KindInfo {
                enabled: props.kinds[i + 1],
                top: pick(kind.key, kind.top),
            };
        }
        let snow = pick("snow", SNOW);
        let snow_side = if props.grass_snow {
            props
                .textures
                .get("grass_snow")
                .and_then(|v| region(texture_key(v)))
                .or(snow)
        } else {
            None
        };
        let roles = texture_names
            .iter()
            .map(|name| role_of(texture_key(name)))
            .collect();
        Self::from_parts(kinds, snow, snow_side, roles)
    }

    /// What the mesher needs for one block: `None` (the usual case) when
    /// Better Grass can't touch it.
    #[inline]
    pub(crate) fn block<'a>(
        &'a self,
        registry: BlockRenderView<'_>,
        state: BlockState,
    ) -> Option<BlockBetter<'a>> {
        let mode = mode();
        if mode == OFF || self.roles.is_empty() {
            return None;
        }
        let table = registry.block_state_table();
        let slot = self
            .slots
            .get(table.table_slot())?
            .get_or_init(|| build_slot(table));
        let flags = *slot.get(u32::from(state) as usize)?;
        if flags & (KIND_MASK | PLANT) == 0 {
            return None;
        }
        Some(BlockBetter {
            table: self,
            slot,
            flags,
            fast: mode == FAST,
        })
    }
}

/// A texture's `kind << 2 | role`.
fn role_of(key: &str) -> u8 {
    if key == SNOW_SIDE {
        return ROLE_SNOW_SIDE;
    }
    if key == GRASS_OVERLAY {
        return (1 << 2) | ROLE_OVERLAY;
    }
    KINDS
        .iter()
        .position(|k| k.side == key)
        .map_or(0, |i| ((i as u8 + 1) << 2) | ROLE_SIDE)
}

/// A block state's flags.
fn flags_for(id: &str, snowy: bool, upper_half: bool) -> u8 {
    if let Some(i) = KINDS.iter().position(|k| k.block == id) {
        return (i as u8 + 1) | if snowy { SNOWY } else { 0 };
    }
    match id {
        "snow" | "snow_block" => SNOW_SOURCE,
        "short_grass" | "fern" | "dead_bush" | "dandelion" | "poppy" | "blue_orchid" | "allium"
        | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip"
        | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" => PLANT,
        "tall_grass" | "large_fern" if !upper_half => PLANT,
        _ if id.ends_with("_sapling") => PLANT,
        _ => 0,
    }
}

fn build_slot(table: BlockStateTable) -> Box<[u8]> {
    (0..table.state_count() as u32)
        .map(|id| {
            let Some(state) = table.try_state(id) else {
                return 0;
            };
            let data = table.block_state_data(state);
            let properties = data.properties();
            flags_for(
                data.id(),
                properties.get("snowy") == Some("true"),
                properties.get("half") == Some("upper"),
            )
        })
        .collect()
}

/// One block's Better Grass, for its quads.
pub(crate) struct BlockBetter<'a> {
    table: &'a BetterGrassTable,
    slot: &'a [u8],
    flags: u8,
    fast: bool,
}

impl BlockBetter<'_> {
    fn flags_at(&self, pos: [i32; 3], get: &dyn Fn([i32; 3]) -> BlockState) -> u8 {
        self.slot
            .get(u32::from(get(pos)) as usize)
            .copied()
            .unwrap_or(0)
    }

    /// What to do with the quad of `texture` facing `direction` on the block
    /// at `pos`.
    pub(crate) fn face(
        &self,
        texture: TextureId,
        direction: Option<Direction>,
        pos: [i32; 3],
        get: &dyn Fn([i32; 3]) -> BlockState,
    ) -> Face {
        let Some(role) = self.table.roles.get(texture.index()).copied() else {
            return Face::Keep;
        };
        if role == 0 {
            return Face::Keep;
        }
        let (dx, dz) = match direction {
            Some(Direction::North) => (0, -1),
            Some(Direction::South) => (0, 1),
            Some(Direction::West) => (-1, 0),
            Some(Direction::East) => (1, 0),
            _ => return Face::Keep,
        };
        let [x, y, z] = pos;
        let own = self.flags & KIND_MASK;
        if role & 3 == ROLE_SNOW_SIDE {
            let Some(snow) = self.table.snow_side else {
                return Face::Keep;
            };
            if self.flags & SNOWY == 0 || own == 0 {
                return Face::Keep;
            }
            return if self.flags_at([x + dx, y, z + dz], get) & SNOW_SOURCE != 0 {
                Face::Replace(snow, Tint::None)
            } else {
                Face::Keep
            };
        }
        let kind = role >> 2;
        if kind != own || self.flags & SNOWY != 0 {
            return Face::Keep;
        }
        let info = self.table.kinds[usize::from(kind)];
        let Some(top) = info.top.filter(|_| info.enabled) else {
            return Face::Keep;
        };
        let below_same = self.flags_at([x + dx, y - 1, z + dz], get) & KIND_MASK == kind;
        if !self.fast && !below_same {
            return Face::Keep;
        }
        if role & 3 == ROLE_OVERLAY {
            return Face::Skip;
        }
        let tint = if KINDS[usize::from(kind) - 1].tinted {
            Tint::Grass
        } else {
            Tint::None
        };
        Face::Replace(top, tint)
    }

    /// Better snow: the snow texture for a quad laid under this plant, when a
    /// snow layer or snow block is beside it.
    pub(crate) fn snow_under(
        &self,
        pos: [i32; 3],
        get: &dyn Fn([i32; 3]) -> BlockState,
    ) -> Option<AtlasRegion> {
        if self.flags & PLANT == 0 {
            return None;
        }
        let snow = self.table.snow?;
        let [x, y, z] = pos;
        [[1, 0], [-1, 0], [0, 1], [0, -1]]
            .into_iter()
            .any(|[dx, dz]| self.flags_at([x + dx, y, z + dz], get) & SNOW_SOURCE != 0)
            .then_some(snow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(sprite: u16) -> AtlasRegion {
        AtlasRegion {
            sprite,
            ..AtlasRegion::UNIT
        }
    }

    fn lookup(name: &str) -> Option<AtlasRegion> {
        Some(region(match name {
            "grass_block_top" => 10,
            "podzol_top" => 11,
            "snow" => 12,
            "custom_top" => 13,
            _ => return None,
        }))
    }

    #[test]
    fn parses_switches_and_textures() {
        let props = Props::parse(
            "# comment\ngrass=true\npodzol = false\ngrass.snow=false\n\
             texture.grass=minecraft:block/custom_top\ntexture.snow=textures/block/snow.png\n",
        );
        assert!(props.kinds[1]);
        assert!(!props.kinds[3]);
        assert!(props.kinds[2]);
        assert!(!props.grass_snow);
        assert_eq!(props.textures["grass"], "minecraft:block/custom_top");
        assert_eq!(texture_key("textures/block/snow.png"), "snow");
        assert_eq!(texture_key("block/x"), "x");
    }

    #[test]
    fn texture_roles() {
        assert_eq!(role_of("grass_block_side"), (1 << 2) | ROLE_SIDE);
        assert_eq!(role_of("grass_block_side_overlay"), (1 << 2) | ROLE_OVERLAY);
        assert_eq!(role_of("podzol_side"), (3 << 2) | ROLE_SIDE);
        assert_eq!(role_of("grass_block_snow"), ROLE_SNOW_SIDE);
        assert_eq!(role_of("stone"), 0);
    }

    #[test]
    fn block_flags() {
        assert_eq!(flags_for("grass_block", false, false), 1);
        assert_eq!(flags_for("grass_block", true, false), 1 | SNOWY);
        assert_eq!(flags_for("warped_nylium", false, false), 6);
        assert_eq!(flags_for("snow", false, false), SNOW_SOURCE);
        assert_eq!(flags_for("short_grass", false, false), PLANT);
        assert_eq!(flags_for("tall_grass", false, true), 0);
        assert_eq!(flags_for("oak_sapling", false, false), PLANT);
        assert_eq!(flags_for("stone", false, false), 0);
    }

    #[test]
    fn pack_overrides_and_switches_resolve() {
        let props = Props::parse("texture.grass=block/custom_top\npodzol=false\n");
        let names = ["grass_block_side", "block/podzol_side"];
        let table = BetterGrassTable::from_props(&props, &lookup, &names);
        assert_eq!(table.kinds[1].top.unwrap().sprite, 13);
        assert!(!table.kinds[3].enabled);
        assert_eq!(table.kinds[3].top.unwrap().sprite, 11);
        assert_eq!(table.snow.unwrap().sprite, 12);
        assert_eq!(
            table.roles,
            vec![(1 << 2) | ROLE_SIDE, (3 << 2) | ROLE_SIDE]
        );
    }

    #[test]
    fn grass_snow_off_has_no_snow_side() {
        let props = Props::parse("grass.snow=false");
        let table = BetterGrassTable::from_props(&props, &lookup, &[]);
        assert!(table.snow_side.is_none());
    }

    /// A table whose states 0..n are `flags`, and a block of `own` flags.
    fn world(
        flags: &'static [u8],
        own: u8,
        fast: bool,
    ) -> (BetterGrassTable, &'static [u8], u8, bool) {
        for name in [
            "grass_block_side",
            "grass_block_side_overlay",
            "grass_block_snow",
            "stone",
        ] {
            TextureId::intern(name);
        }
        let names = TextureId::all_names();
        let table = BetterGrassTable::from_props(&Props::default(), &lookup, &names);
        (table, flags, own, fast)
    }

    fn state(i: u32) -> BlockState {
        BlockState::try_from(i).unwrap()
    }

    // States: 0 air, 1 grass, 2 snowy grass, 3 snow layer, 4 short grass.
    const STATES: &[u8] = &[0, 1, 1 | SNOWY, SNOW_SOURCE, PLANT];

    fn face(own: u8, fast: bool, texture: &str, below: u32, beside: u32) -> Face {
        let (table, slot, own, fast) = world(STATES, own, fast);
        let better = BlockBetter {
            table: &table,
            slot,
            flags: own,
            fast,
        };
        // The block is at y 5; the one beside it, then the one diagonally
        // below it.
        better.face(
            TextureId::intern(texture),
            Some(Direction::South),
            [0, 5, 0],
            &|[_, y, _]| state(if y == 5 { beside } else { below }),
        )
    }

    #[test]
    fn fancy_needs_the_same_block_below_beside() {
        assert!(matches!(
            face(1, false, "grass_block_side", 1, 0),
            Face::Replace(r, Tint::Grass) if r.sprite == 10
        ));
        assert!(matches!(
            face(1, false, "grass_block_side", 0, 0),
            Face::Keep
        ));
        // A snowy grass block below counts as grass.
        assert!(matches!(
            face(1, false, "grass_block_side", 2, 0),
            Face::Replace(..)
        ));
        assert!(matches!(
            face(1, false, "grass_block_side_overlay", 1, 0),
            Face::Skip
        ));
        assert!(matches!(
            face(1, false, "grass_block_side_overlay", 0, 0),
            Face::Keep
        ));
    }

    #[test]
    fn fast_uses_the_top_on_every_side() {
        assert!(matches!(
            face(1, true, "grass_block_side", 0, 0),
            Face::Replace(..)
        ));
        assert!(matches!(face(1, true, "stone", 0, 0), Face::Keep));
    }

    #[test]
    fn snowy_grass_side_is_snow_beside_snow() {
        assert!(matches!(
            face(1 | SNOWY, true, "grass_block_snow", 0, 3),
            Face::Replace(r, Tint::None) if r.sprite == 12
        ));
        assert!(matches!(
            face(1 | SNOWY, true, "grass_block_snow", 0, 0),
            Face::Keep
        ));
        // A grass block without snow keeps it.
        assert!(matches!(
            face(1, true, "grass_block_snow", 0, 3),
            Face::Keep
        ));
    }

    #[test]
    fn snow_beside_a_plant_gives_a_snow_layer() {
        let (table, slot, _, _) = world(STATES, PLANT, false);
        let better = BlockBetter {
            table: &table,
            slot,
            flags: PLANT,
            fast: false,
        };
        let snow_east = |[x, _, _]: [i32; 3]| state(if x == 1 { 3 } else { 0 });
        assert_eq!(better.snow_under([0, 5, 0], &snow_east).unwrap().sprite, 12);
        assert!(better.snow_under([0, 5, 0], &|_| state(0)).is_none());
        let grass = BlockBetter { flags: 1, ..better };
        assert!(grass.snow_under([0, 5, 0], &snow_east).is_none());
    }
}
