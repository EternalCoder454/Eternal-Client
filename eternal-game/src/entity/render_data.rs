//! What the entity renderer reads off an entity that the entity itself keeps
//! or looks up: its armor's equipment assets, eye height, bounds and variant
//! order (Eternal: from the entity renderer, 2026-12-15 crate split).

use std::sync::Arc;

use pomme_item::ItemStack;
use pomme_item::components::{DyedColor, EquipmentSlot, Equippable};
use pomme_registry::builtin::EntityKind;

use crate::entity::dimensions;

#[derive(Clone, Debug)]
pub struct ArmorRenderInfo {
    pub asset_id: Arc<str>,
    pub dyed_color: Option<u32>,
}

pub fn armor_render_info(item: Option<&ItemStack>, slot: EquipmentSlot) -> Option<ArmorRenderInfo> {
    let item = item?;
    if item.component::<Equippable>()?.slot != slot {
        return None;
    }
    equipment_render_info(item)
}

/// The stack's equipment asset and dye, whatever its `Equippable` slot
/// (vanilla `LlamaDecorLayer` checks only `assetId().isPresent()`).
pub fn equipment_render_info(item: &ItemStack) -> Option<ArmorRenderInfo> {
    let equippable = item.component::<Equippable>()?;
    let asset_id = equippable.asset_id.as_ref()?.to_string().into();
    // Eternal: a custom item texture rule's armor or elytra asset.
    let asset_id = item
        .as_present()
        .and_then(eternal_bake::cit::armor_asset_for)
        .map_or(asset_id, Into::into);
    let dyed_color = item
        .component::<DyedColor>()
        .map(|color| color.rgb as u32 & 0x00ff_ffff);
    Some(ArmorRenderInfo {
        asset_id,
        dyed_color,
    })
}

/// Armor slots in `EntityRenderInfo::armor` order.
pub const ARMOR_SLOTS: [EquipmentSlot; 4] = [
    EquipmentSlot::Head,
    EquipmentSlot::Chest,
    EquipmentSlot::Legs,
    EquipmentSlot::Feet,
];

pub fn armor_render_infos(items: &[ItemStack]) -> [Option<ArmorRenderInfo>; 4] {
    std::array::from_fn(|i| armor_render_info(items.get(i), ARMOR_SLOTS[i]))
}

pub const CAT_VARIANT_ORDER: &[&str] = &[
    "all_black",
    "black",
    "british_shorthair",
    "calico",
    "jellie",
    "persian",
    "ragdoll",
    "red",
    "siamese",
    "tabby",
    "white",
];

/// Standing eye height, which positions a sleeper on its bed and a
/// spectator's camera on the entity it spectates.
pub fn standing_eye_height(kind: EntityKind, is_baby: bool) -> f32 {
    match kind {
        _ if is_baby => dimensions::EntityDimensions::baby_eye_height(kind),
        _ => dimensions::EntityDimensions::eye_height(kind),
    }
}

/// Vanilla (width, height) hitbox per supported mob, scaled for babies; used to
/// build the cull bounding sphere.
pub fn entity_bounds(kind: EntityKind, is_baby: bool) -> (f32, f32) {
    let (w, h) = match kind {
        EntityKind::Pig => (0.9, 0.9),
        EntityKind::Cow => (0.9, 1.4),
        EntityKind::Chicken => (0.4, 0.7),
        EntityKind::Sheep => (0.9, 1.3),
        EntityKind::Zombie
        | EntityKind::Husk
        | EntityKind::Drowned
        | EntityKind::Frostbite
        | EntityKind::ZombieVillager
        | EntityKind::Villager
        | EntityKind::Witch => (0.6, 1.95),
        EntityKind::Skeleton | EntityKind::Stray | EntityKind::Bogged => (0.6, 1.99),
        EntityKind::WitherSkeleton => (0.7, 2.4),
        EntityKind::Creeper => (0.6, 1.7),
        EntityKind::Spider => (1.4, 0.9),
        EntityKind::Silverfish => (0.4, 0.3),
        EntityKind::Enderman => (0.6, 2.9),
        EntityKind::Slime => (0.52, 0.52),
        EntityKind::Wolf => (0.6, 0.85),
        EntityKind::Cat | EntityKind::Ocelot => (0.6, 0.7),
        EntityKind::Rabbit => (0.49, 0.6),
        EntityKind::Horse
        | EntityKind::Mule
        | EntityKind::SkeletonHorse
        | EntityKind::ZombieHorse => (1.3964844, 1.6),
        EntityKind::Donkey => (1.3964844, 1.5),
        EntityKind::Squid | EntityKind::GlowSquid => (0.8, 0.8),
        EntityKind::Bat => (0.5, 0.9),
        EntityKind::Sniffer => (1.9, 1.75),
        EntityKind::Cod => (0.5, 0.3),
        // Salmon/pufferfish scale with their variant; use the largest.
        EntityKind::Salmon => (1.05, 0.6),
        EntityKind::TropicalFish => (0.5, 0.4),
        EntityKind::Pufferfish => (0.7, 0.7),
        EntityKind::IronGolem => (1.4, 2.7),
        EntityKind::Player => (0.6, 1.8),
        _ => {
            let d = dimensions::EntityDimensions::of(kind);
            (d.width, d.height)
        }
    };
    if is_baby {
        let baby = dimensions::EntityDimensions::scalable(w, h).baby(kind);
        (baby.width, baby.height)
    } else {
        (w, h)
    }
}
