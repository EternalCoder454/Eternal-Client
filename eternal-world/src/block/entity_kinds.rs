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
