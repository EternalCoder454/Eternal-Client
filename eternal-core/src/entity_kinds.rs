//! Eternal: entity-kind groups the network translation and the client both
//! test (2026-12-15 crate split).

use pomme_registry::builtin::EntityKind;

/// `BlockDisplay`, `ItemDisplay` and `TextDisplay`.
pub fn is_display(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::BlockDisplay | EntityKind::ItemDisplay | EntityKind::TextDisplay
    )
}

/// `AbstractMinecart`'s subclasses.
pub const MINECART_KINDS: [EntityKind; 7] = [
    EntityKind::Minecart,
    EntityKind::ChestMinecart,
    EntityKind::CommandBlockMinecart,
    EntityKind::FurnaceMinecart,
    EntityKind::HopperMinecart,
    EntityKind::SpawnerMinecart,
    EntityKind::TntMinecart,
];

pub fn is_minecart(kind: EntityKind) -> bool {
    MINECART_KINDS.contains(&kind)
}

pub fn is_arrow(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Arrow | EntityKind::SpectralArrow | EntityKind::Trident
    )
}

pub fn is_item_frame(kind: EntityKind) -> bool {
    matches!(kind, EntityKind::ItemFrame | EntityKind::GlowItemFrame)
}
