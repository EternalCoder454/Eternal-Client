//! Eternal: which blocks the block-entity pipeline draws instead of the
//! chunk mesher, by name (moved here from the client's `world::block_entity`
//! and `block_entity_client` so block render properties need no renderer).

use pomme_registry::builtin::BlockEntityKind;

/// Blocks the block-entity pipeline draws in place of chunk geometry. The
/// chunk mesher skips these (their block models are particle-texture-only,
/// which would otherwise fall back to a full cube of that texture); other
/// block-entity blocks either have real block models or placeholder cubes.
pub fn rendered_kind(name: &str) -> Option<BlockEntityKind> {
    match name {
        "chest" => Some(BlockEntityKind::Chest),
        "trapped_chest" => Some(BlockEntityKind::TrappedChest),
        "ender_chest" => Some(BlockEntityKind::EnderChest),
        // Copper chests share vanilla's `chest` block entity type; the
        // weathering stage only picks the texture.
        s if s.ends_with("copper_chest") => Some(BlockEntityKind::Chest),
        s if s == "shulker_box" || s.ends_with("_shulker_box") => Some(BlockEntityKind::ShulkerBox),
        s if s.ends_with("_banner") => Some(BlockEntityKind::Banner),
        "decorated_pot" => Some(BlockEntityKind::DecoratedPot),
        "end_portal" => Some(BlockEntityKind::EndPortal),
        "end_gateway" => Some(BlockEntityKind::EndGateway),
        _ => None,
    }
}

/// The skull and head kinds, vanilla `SkullBlock.Types`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkullKind {
    Skeleton,
    WitherSkeleton,
    Player,
    Zombie,
    Creeper,
    Piglin,
    Dragon,
}

impl SkullKind {
    pub const ALL: [Self; 7] = [
        Self::Skeleton,
        Self::WitherSkeleton,
        Self::Player,
        Self::Zombie,
        Self::Creeper,
        Self::Piglin,
        Self::Dragon,
    ];

    /// The item and its default texture (`SkullBlockRenderer.SKIN_BY_TYPE`;
    /// the player's is `DefaultPlayerSkin`'s wide Steve).
    pub fn item_and_texture(self) -> (&'static str, &'static str) {
        match self {
            Self::Skeleton => ("skeleton_skull", "entity/skeleton/skeleton"),
            Self::WitherSkeleton => ("wither_skeleton_skull", "entity/skeleton/wither_skeleton"),
            Self::Player => ("player_head", "entity/player/wide/steve"),
            Self::Zombie => ("zombie_head", "entity/zombie/zombie"),
            Self::Creeper => ("creeper_head", "entity/creeper/creeper"),
            Self::Piglin => ("piglin_head", "entity/piglin/piglin"),
            Self::Dragon => ("dragon_head", "entity/enderdragon/dragon"),
        }
    }

    /// The model layer's texture size.
    pub fn texture_size(self) -> (u32, u32) {
        match self {
            // `createMobHeadLayer`.
            Self::Skeleton | Self::WitherSkeleton | Self::Creeper => (64, 32),
            Self::Player | Self::Zombie | Self::Piglin => (64, 64),
            Self::Dragon => (256, 256),
        }
    }
}

/// Whether the chunk mesher leaves a block out because its block model is
/// particle-only, which would draw a cube: a skull or a conduit.
pub fn hides_block_model(name: &str) -> bool {
    name == "conduit" || skull_kind(name).is_some()
}

/// The skull or head kind of a block name, and whether it is the wall
/// block.
pub fn skull_kind(name: &str) -> Option<(SkullKind, bool)> {
    let (base, wall) = match name.strip_suffix("_wall_skull") {
        Some(base) => (format!("{base}_skull"), true),
        None => match name.strip_suffix("_wall_head") {
            Some(base) => (format!("{base}_head"), true),
            None => (name.to_owned(), false),
        },
    };
    let kind = match base.as_str() {
        "skeleton_skull" => SkullKind::Skeleton,
        "wither_skeleton_skull" => SkullKind::WitherSkeleton,
        "player_head" => SkullKind::Player,
        "zombie_head" => SkullKind::Zombie,
        "creeper_head" => SkullKind::Creeper,
        "piglin_head" => SkullKind::Piglin,
        "dragon_head" => SkullKind::Dragon,
        _ => return None,
    };
    Some((kind, wall))
}

/// Blocks vanilla backs with a block entity. Used to suppress missing-model
/// warnings and to detect stale block-entity map entries; the subset the BE
/// pipeline actually draws is [`rendered_kind`].
pub fn is_block_entity_block(name: &str) -> bool {
    rendered_kind(name).is_some() // chests, copper chests, shulker boxes
        || matches!(
        name,
        // Signs
        | "oak_sign" | "spruce_sign" | "birch_sign" | "jungle_sign" | "acacia_sign" | "dark_oak_sign"
        | "mangrove_sign" | "cherry_sign" | "pale_oak_sign" | "bamboo_sign"
        | "crimson_sign" | "warped_sign"
        | "oak_wall_sign" | "spruce_wall_sign" | "birch_wall_sign" | "jungle_wall_sign"
        | "acacia_wall_sign" | "dark_oak_wall_sign" | "mangrove_wall_sign" | "cherry_wall_sign"
        | "pale_oak_wall_sign" | "bamboo_wall_sign"
        | "crimson_wall_sign" | "warped_wall_sign"
        | "oak_hanging_sign" | "spruce_hanging_sign" | "birch_hanging_sign" | "jungle_hanging_sign"
        | "acacia_hanging_sign" | "dark_oak_hanging_sign" | "mangrove_hanging_sign"
        | "cherry_hanging_sign" | "pale_oak_hanging_sign" | "bamboo_hanging_sign"
        | "crimson_hanging_sign" | "warped_hanging_sign"
        | "oak_wall_hanging_sign" | "spruce_wall_hanging_sign" | "birch_wall_hanging_sign"
        | "jungle_wall_hanging_sign" | "acacia_wall_hanging_sign" | "dark_oak_wall_hanging_sign"
        | "mangrove_wall_hanging_sign" | "cherry_wall_hanging_sign" | "pale_oak_wall_hanging_sign"
        | "bamboo_wall_hanging_sign" | "crimson_wall_hanging_sign" | "warped_wall_hanging_sign"
        // Banners
        | "white_banner" | "orange_banner" | "magenta_banner" | "light_blue_banner"
        | "yellow_banner" | "lime_banner" | "pink_banner" | "gray_banner"
        | "light_gray_banner" | "cyan_banner" | "purple_banner" | "blue_banner"
        | "brown_banner" | "green_banner" | "red_banner" | "black_banner"
        | "white_wall_banner" | "orange_wall_banner" | "magenta_wall_banner" | "light_blue_wall_banner"
        | "yellow_wall_banner" | "lime_wall_banner" | "pink_wall_banner" | "gray_wall_banner"
        | "light_gray_wall_banner" | "cyan_wall_banner" | "purple_wall_banner" | "blue_wall_banner"
        | "brown_wall_banner" | "green_wall_banner" | "red_wall_banner" | "black_wall_banner"
        // Skulls / heads
        | "skeleton_skull" | "skeleton_wall_skull"
        | "wither_skeleton_skull" | "wither_skeleton_wall_skull"
        | "zombie_head" | "zombie_wall_head"
        | "player_head" | "player_wall_head"
        | "creeper_head" | "creeper_wall_head"
        | "dragon_head" | "dragon_wall_head"
        | "piglin_head" | "piglin_wall_head"
        // Misc block entities
        | "conduit" | "decorated_pot" | "end_portal" | "end_gateway"
        | "beacon" | "spawner" | "trial_spawner" | "vault"
        | "brewing_stand" | "chiseled_bookshelf" | "lectern" | "campfire" | "soul_campfire" | "enchanting_table"
        | "beehive" | "bee_nest" | "bell" | "suspicious_sand" | "suspicious_gravel"
        | "crafter"
    )
}

/// Vanilla `RenderShape.INVISIBLE`: blocks with no model of their own.
pub fn is_invisible_block(name: &str) -> bool {
    matches!(
        name,
        "air"
            | "cave_air"
            | "void_air"
            | "barrier"
            | "light"
            | "structure_void"
            | "moving_piston"
            | "water"
            | "lava"
            | "bubble_column"
            | "end_portal"
            | "end_gateway"
    )
}

/// 16 dye colors in vanilla `DyeColor` ordinal order.
pub const DYE_COLOR_NAMES: [&str; 16] = [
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

/// Vanilla `DyeColor.getTextureDiffuseColor` — the modern dye table used by
/// collar layers (`WOOL_COLOR_RGBA` above is the legacy wool table).
pub const DYE_COLOR_RGBA: [[f32; 4]; 16] = [
    dye_rgb(0xF9FFFE), // 0 white
    dye_rgb(0xF9801D), // 1 orange
    dye_rgb(0xC74EBD), // 2 magenta
    dye_rgb(0x3AB3DA), // 3 light_blue
    dye_rgb(0xFED83D), // 4 yellow
    dye_rgb(0x80C71F), // 5 lime
    dye_rgb(0xF38BAA), // 6 pink
    dye_rgb(0x474F52), // 7 gray
    dye_rgb(0x9D9D97), // 8 light_gray
    dye_rgb(0x169C9C), // 9 cyan
    dye_rgb(0x8932B8), // 10 purple
    dye_rgb(0x3C44AA), // 11 blue
    dye_rgb(0x835432), // 12 brown
    dye_rgb(0x5E7C16), // 13 green
    dye_rgb(0xB02E26), // 14 red
    dye_rgb(0x1D1D21), // 15 black
];

/// Out-of-range ids are white (vanilla `DyeColor.byId`).
pub fn dye_color_tint(color: u8) -> [f32; 4] {
    DYE_COLOR_RGBA
        .get(color as usize)
        .copied()
        .unwrap_or(DYE_COLOR_RGBA[0])
}

const fn dye_rgb(hex: u32) -> [f32; 4] {
    let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
    let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
    let b = (hex & 0xFF) as f32 / 255.0;
    [r, g, b, 1.0]
}
