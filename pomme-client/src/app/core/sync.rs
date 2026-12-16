//! Death, attribute mirrors, chunk detail, FOV, paintings.

#[allow(unused_imports)]
use super::*;

/// Where a dead local player goes: the death screen, or straight to a respawn
/// when the server disabled the screen (`showDeathScreen`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeathRoute {
    ShowDeathScreen,
    Respawn,
}

pub(crate) fn death_route(show_death_screen: bool) -> DeathRoute {
    if show_death_screen {
        DeathRoute::ShowDeathScreen
    } else {
        DeathRoute::Respawn
    }
}

pub(super) fn sync_respawn_attributes(player: &mut LocalPlayer, keep_attribute_modifiers: bool) {
    if keep_attribute_modifiers {
        // `assignAllValues` dirties every instance.
        sync_player_attribute_mirrors(player, |_| true);
    } else {
        // Vanilla constructs a fresh player attribute map, then copies only
        // old base values into it; only a base that differs from the
        // supplier default dirties its instance.
        player.attributes.clear_modifiers();
        let dirty: Vec<AttributeKind> = AttributeKind::ALL
            .into_iter()
            .filter(|&kind| {
                player
                    .attributes
                    .instance(kind)
                    .map(AttributeInstance::base_value)
                    != kind.player_base_value()
            })
            .collect();
        sync_player_attribute_mirrors(player, |kind| dirty.contains(&kind));
    }
}

/// Refresh the fields current consumers read from an attribute map. `dirty`
/// gates vanilla `LivingEntity.onAttributeUpdated`'s clamps, which only run
/// for instances that changed.
pub(super) fn sync_living_attribute_mirrors(
    attributes: &AttributeMap,
    health: &mut f32,
    max_health: &mut f32,
    camera_distance: &mut f32,
    dirty: impl Fn(AttributeKind) -> bool,
) {
    if let Some(value) = attributes.value(AttributeKind::MaxHealth) {
        *max_health = value as f32;
        if dirty(AttributeKind::MaxHealth) {
            *health = health.min(*max_health);
        }
    }
    if let Some(value) = attributes.value(AttributeKind::CameraDistance) {
        *camera_distance = value as f32;
    }
    // TODO: SCALE refreshes dimensions in vanilla once Pomme consumes it.
}

pub(super) fn sync_player_attribute_mirrors(
    player: &mut LocalPlayer,
    dirty: impl Fn(AttributeKind) -> bool,
) {
    let attributes = &player.attributes;
    sync_living_attribute_mirrors(
        attributes,
        &mut player.health,
        &mut player.max_health,
        &mut player.camera_distance,
        &dirty,
    );
    if let Some(value) = attributes.value(AttributeKind::Armor) {
        player.armor = value.floor() as u32;
    }
    if dirty(AttributeKind::MaxAbsorption)
        && let Some(value) = attributes.value(AttributeKind::MaxAbsorption)
    {
        player.absorption = player.absorption.min(value as f32);
    }
}

/// LOD level for a column: full detail within `detail` chunks (the Chunk
/// Detail setting), half resolution to twice that, quarter beyond. Off keeps
/// every column at full detail.
pub(crate) fn chunk_lod(
    pos: eternal_world::position::ChunkPos,
    player: eternal_world::position::ChunkPos,
    detail: u32,
) -> u32 {
    if detail >= eternal_client_core::ui::menu::CHUNK_DETAIL_OFF {
        return 0;
    }
    let dx = (pos.x - player.x).unsigned_abs();
    let dz = (pos.z - player.z).unsigned_abs();
    let dist = dx.max(dz);
    if dist <= detail {
        0
    } else if dist <= detail * 2 {
        1
    } else {
        2
    }
}

/// The [`Worn`](eternal_game::player::interaction::Worn) for `stack`, if it's a
/// swappable equippable.
pub(super) fn worn_for<'a>(
    stack: Option<&pomme_item::ItemStackData>,
    inventory: &'a eternal_game::player::inventory::Inventory,
    selected: u8,
    creative: bool,
    registries: &eternal_game::net::registry_holder::RegistryHolder,
) -> eternal_game::player::interaction::Worn<'a> {
    use pomme_item::components::{Enchantments, Equippable};
    use pomme_registry::DataRegistry;

    let Some(equippable) = stack
        .and_then(|s| s.component::<Equippable>())
        .filter(|e| e.swappable)
    else {
        return Default::default();
    };
    let worn = inventory.equipped(equippable.slot, selected);
    let locked = !creative
        && worn
            .and_then(|w| w.component::<Enchantments>())
            .is_some_and(|e| {
                e.levels.iter().any(|(enchantment, _)| {
                    // `EnchantmentEffectComponents.PREVENT_ARMOR_CHANGE`.
                    registries
                        .entry(
                            &eternal_net_client::net::ENCHANTMENT_REGISTRY.into(),
                            enchantment.protocol_id(),
                        )
                        .and_then(|(_, data)| data.compound("effects"))
                        .is_some_and(|effects| effects.contains("minecraft:prevent_armor_change"))
                })
            });
    eternal_game::player::interaction::Worn {
        stack: worn,
        locked,
    }
}

/// Vanilla `AbstractClientPlayer.getFieldOfViewModifier`, narrowed over the
/// first second of `bow_draw_ticks`. `effect_scale` is the `fovEffectScale`
/// accessibility value (1.0 = full effect).
pub(super) fn compute_fov_modifier(
    player: &LocalPlayer,
    bow_draw_ticks: Option<i32>,
    effect_scale: f32,
) -> f32 {
    let mut modifier = 1.0;
    if player.flying {
        modifier *= 1.1;
    }
    if player.walk_speed != 0.0 {
        let speed_factor =
            player.attribute(AttributeKind::MovementSpeed) as f32 / player.walk_speed;
        modifier *= (speed_factor + 1.0) / 2.0;
    }
    if let Some(ticks) = bow_draw_ticks {
        let scale = (ticks as f32 / 20.0).min(1.0);
        modifier *= 1.0 - scale * scale * 0.15;
    }
    1.0_f32.lerp(modifier, effect_scale)
}

pub(super) const DEFAULT_PAINTING: pomme_protocol::entity_data::PaintingVariant =
    pomme_protocol::entity_data::PaintingVariant::Registered(0);

/// The shared position map takes a painting's or frame's centre, which its
/// block, facing and contents set.
pub(super) fn sync_hanging_position(game: &mut GameState, id: i32) {
    if let Some(e) = game.non_living_store.get(id)
        && e.is_hanging()
    {
        game.entity_positions.insert(id, e.position);
    }
}

/// A painting's `Holder<PaintingVariant>`: a synced `painting_variant` entry
/// by id, or the variant sent inline.
pub(super) fn painting_shape(
    registries: &eternal_game::net::registry_holder::RegistryHolder,
    variant: &pomme_protocol::entity_data::PaintingVariant,
) -> Option<eternal_game::entity::non_living::PaintingShape> {
    use eternal_game::entity::non_living::PaintingShape;
    use pomme_protocol::entity_data::PaintingVariant;
    match variant {
        PaintingVariant::Registered(id) => {
            let (_, entry) = registries.entry(
                &eternal_net_client::net::PAINTING_VARIANT_REGISTRY.into(),
                *id,
            )?;
            Some(PaintingShape {
                width: entry.int("width")?,
                height: entry.int("height")?,
                asset_id: full_identifier(&entry.string("asset_id")?.to_str()),
            })
        }
        PaintingVariant::Direct {
            width,
            height,
            asset_id,
        } => Some(PaintingShape {
            width: *width,
            height: *height,
            asset_id: full_identifier(asset_id),
        }),
    }
}

/// An asset id as the painting textures key it: namespace and path in full.
pub(super) fn full_identifier(id: &str) -> String {
    let id = pomme_registry::Identifier::new(id);
    format!("{}:{}", id.namespace(), id.path())
}
