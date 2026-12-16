//! What a menu's slots take, for the click prediction (Eternal: from the
//! workstation and brewing stand screens, 2026-12-15 crate split).

use pomme_item::ItemStackData;
use pomme_registry::builtin::ItemKind;

use crate::player::inventory::item_resource_name;

/// The brewing stand's ingredient slot.
pub const SLOT_INGREDIENT: u16 = 3;
/// The brewing stand's blaze powder slot.
pub const SLOT_FUEL: u16 = 4;

/// `ItemTags.BEACON_PAYMENT_ITEMS`.
pub fn is_beacon_payment(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::NetheriteIngot
            | ItemKind::Emerald
            | ItemKind::Diamond
            | ItemKind::GoldIngot
            | ItemKind::IronIngot
    )
}

/// `GrindstoneMenu`'s input slots take damageable or enchanted items;
/// durability and enchantments aren't checked here, so the server settles
/// the rest.
pub fn grindstone_accepts(_item: &ItemStackData) -> bool {
    true
}

/// A `*_banner` item (`BannerItem`).
pub fn is_banner(kind: ItemKind) -> bool {
    item_resource_name(kind).ends_with("_banner")
}

/// A `*_banner_pattern` item (`ItemTags.LOOM_PATTERNS`).
pub fn is_banner_pattern(kind: ItemKind) -> bool {
    item_resource_name(kind).ends_with("_banner_pattern")
}

/// The banner pattern textures `SpriteId::BannerPattern` indexes, `base`
/// first (the banner's own layer).
pub const BANNER_PATTERN_ASSETS: [&str; 43] = [
    "base",
    "border",
    "bricks",
    "circle",
    "creeper",
    "cross",
    "curly_border",
    "diagonal_left",
    "diagonal_right",
    "diagonal_up_left",
    "diagonal_up_right",
    "flow",
    "flower",
    "globe",
    "gradient",
    "gradient_up",
    "guster",
    "half_horizontal",
    "half_horizontal_bottom",
    "half_vertical",
    "half_vertical_right",
    "mojang",
    "piglin",
    "rhombus",
    "skull",
    "small_stripes",
    "square_bottom_left",
    "square_bottom_right",
    "square_top_left",
    "square_top_right",
    "straight_cross",
    "stripe_bottom",
    "stripe_center",
    "stripe_downleft",
    "stripe_downright",
    "stripe_left",
    "stripe_middle",
    "stripe_right",
    "stripe_top",
    "triangle_bottom",
    "triangle_top",
    "triangles_bottom",
    "triangles_top",
];
