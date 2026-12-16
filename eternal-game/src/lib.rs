//! Eternal Client's game state (Eternal, 2026-12-15 crate split): entities,
//! physics, the player, the world, recipes, trades and particles, without
//! the renderer, the UI or the network connection.
//!
//! How to add:
//! - **Entity state** read from entity data: `entity/` (one file per mob or
//!   feature, e.g. `entity/warden.rs`), filled from the packets applied in
//!   `pomme-client/src/app/core/network.rs`.
//! - **Local player behaviour**: `player/` (inventory, clicks, interaction) and
//!   `physics/` for movement, following vanilla `LocalPlayer`.
//! - **A particle**: `particle/` and `particle.rs`.
//!
//! Test with `cargo test -p eternal-game`, then `tests/ingame/player/` or
//! `tests/ingame/entities/` scripts.

pub mod advancement;
pub mod boss_bar;
pub mod chat;
pub mod client_options;
pub mod dialog;
pub mod entity;
pub mod item_display;
pub mod net;
pub mod particle;
pub mod physics;
pub mod player;
pub mod recipe;
pub mod scoreboard;
pub mod tool;
pub mod trade;
pub mod user;
pub mod world;

pub use eternal_audio as audio;
pub use eternal_core::{attribute, mob_effect, shrink, util, version};
pub use eternal_resources as resources;
pub use eternal_text::{lang, text_span};
pub use eternal_world::position;

/// The renderer crates the game state reads: terrain lighting and the entity
/// and block entity models.
pub mod renderer {
    pub use eternal_models::{block_entity_model, entity_model, optifine_entity};
    pub use eternal_terrain::chunk;
}

/// Helpers shared by unit tests.
#[cfg(test)]
pub mod test_util {
    pub use eternal_resources::test_util::*;
}
