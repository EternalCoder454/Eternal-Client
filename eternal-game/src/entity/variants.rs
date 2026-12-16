//! Which of a mob's renderer variants a registry entry is (Eternal: from the
//! packet handler, 2026-12-15 crate split).

use pomme_registry::Identifier;
use pomme_registry::builtin::EntityKind;

use crate::entity::render_data::CAT_VARIANT_ORDER;
use crate::net::registry_holder::RegistryHolder;

/// Each mob's flattened variant pool by registry path; the net handler
/// resolves synced registry entries by name against these same slices (so
/// their order is pomme's, not the protocol id's), and the renderer
/// constructor asserts the pools line up.
pub const CHICKEN_VARIANT_ORDER: &[&str] = &["temperate", "warm", "cold"];
pub const COW_VARIANT_ORDER: &[&str] = &["temperate", "cold", "warm"];
/// The frog's pool order, matching its `MobDef` texture table.
pub const FROG_VARIANT_ORDER: &[&str] = &["temperate", "warm", "cold"];
/// The zombie nautilus' pool order: plain, then the coral-grown `warm`.
pub const ZOMBIE_NAUTILUS_VARIANT_ORDER: &[&str] = &["temperate", "warm"];
/// Wolf pool interleaves 3 state textures (wild/tame/angry) per variant.
pub const WOLF_VARIANT_ORDER: &[&str] = &[
    "pale", "spotted", "snowy", "black", "ashen", "rusty", "woods", "chestnut", "striped",
];

/// A registry-backed mob's variant registry, renderer pool order, asset
/// prefix and vanilla's default texture variant.
pub fn variant_pool(
    kind: EntityKind,
) -> Option<(
    &'static str,
    &'static [&'static str],
    &'static str,
    &'static str,
)> {
    Some(match kind {
        EntityKind::Cow => (
            "minecraft:cow_variant",
            COW_VARIANT_ORDER,
            "entity/cow/cow_",
            "temperate",
        ),
        EntityKind::Chicken => (
            "minecraft:chicken_variant",
            CHICKEN_VARIANT_ORDER,
            "entity/chicken/chicken_",
            "temperate",
        ),
        EntityKind::Cat => (
            "minecraft:cat_variant",
            CAT_VARIANT_ORDER,
            "entity/cat/cat_",
            "tabby",
        ),
        // TODO: wolf NBT nests its textures (assets.wild, no flat
        // asset_id/model), so datapack wolves only resolve by registry path.
        EntityKind::Wolf => (
            "minecraft:wolf_variant",
            WOLF_VARIANT_ORDER,
            "entity/wolf/wolf_",
            "pale",
        ),
        EntityKind::Frog => (
            "minecraft:frog_variant",
            FROG_VARIANT_ORDER,
            "entity/frog/frog_",
            "temperate",
        ),
        // Its asset ids don't share a prefix with the variant names, so the
        // lookup falls through to the `model` field and then the entry's name.
        EntityKind::ZombieNautilus => (
            "minecraft:zombie_nautilus_variant",
            ZOMBIE_NAUTILUS_VARIANT_ORDER,
            "entity/nautilus/zombie_nautilus_",
            "temperate",
        ),
        _ => return None,
    })
}

/// The slot of the variant called `name` in `kind`'s pool; the default's
/// for a name absent or the server doesn't have, which leaves a mob the
/// default it was built with.
pub fn named_variant_index(
    registry_holder: &RegistryHolder,
    kind: EntityKind,
    name: Option<&Identifier>,
) -> Option<u32> {
    let (registry, order, _, default) = variant_pool(kind)?;
    let protocol_id =
        name.and_then(|name| registry_holder.protocol_id(&Identifier::new(registry), name));
    Some(match protocol_id {
        Some(protocol_id) => variant_index(registry_holder, kind, protocol_id),
        None => order.iter().position(|p| *p == default).unwrap_or(0) as u32,
    })
}

/// Resolves a variant registry holder id to the mob's renderer pool slot.
/// Matches vanilla, which reads the entry's synced NBT and never the registry
/// id: a known `asset_id` picks the exact slot, else the `model` field picks
/// the mesh (its values name slots; absent means "normal" = slot 0), else the
/// registry path as a last resort for entries synced without NBT.
pub fn variant_index(registry_holder: &RegistryHolder, kind: EntityKind, protocol_id: u32) -> u32 {
    let Some((registry, order, asset_prefix, default)) = variant_pool(kind) else {
        return 0;
    };
    let order_pos = |name: &str| order.iter().position(|p| *p == name).map(|i| i as u32);
    let fallback = order_pos(default).unwrap_or(0);
    // Position == protocol id only holds while every entry carries NBT
    // (the holder takes NBT-less ones out). Entries the server skips for a
    // pack pomme claimed are filled in first (`net::known_packs`).
    let Some((ident, nbt)) = registry_holder.entry(&Identifier::new(registry), protocol_id) else {
        return fallback;
    };
    if let Some(asset) = nbt.string("asset_id").map(|s| s.to_str())
        && let Some(suffix) = asset
            .strip_prefix("minecraft:")
            .unwrap_or(&asset)
            .strip_prefix(asset_prefix)
        && let Some(i) = order_pos(suffix)
    {
        return i;
    }
    if let Some(model) = nbt.string("model").map(|s| s.to_str())
        && let Some(i) = order_pos(&model)
    {
        return i;
    }
    order_pos(ident.path()).unwrap_or(fallback)
}
