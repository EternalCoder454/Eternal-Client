//! Eternal Client's renderer (Eternal, 2026-12-15 crate split): the
//! Vulkan pipelines for the world, entities, items, text, menus and shader
//! packs.
//!
//! How to add:
//! - **A pipeline**: a module in `renderer/pipelines/`, listed in
//!   `renderer/pipelines/mod.rs`; its shaders in `shaders/`, compiled by the
//!   list in `build.rs`; a field on `Renderer` (`renderer/mod.rs`) made in
//!   `renderer/boot.rs`, and its draw placed in `renderer/render_frame.rs`.
//! - **A mob**: its model in `eternal-models`, then its entry (textures,
//!   variants, `AnimationType`) in
//!   `renderer/pipelines/entity_renderer/mob_defs.rs` and its pose in
//!   `entity_renderer/poses.rs` (`compute_base_anim`).
//! - **Something a shader pack draws**: a `PackGeometry` in
//!   `renderer/pipelines/shaderpack.rs` plus a `Geometry` in
//!   `eternal-shaderpack/src/prelude.rs`.
//!
//! Test with `cargo test -p eternal-render`, then `tests/ingame/world/` or
//! `tests/ingame/entities/` scripts with screenshots.

pub mod particle_probe;
pub mod renderer;
pub mod shaderpack;

pub use eternal_core::{attribute, mob_effect, util, version};
pub use eternal_game::{
    entity, item_display, particle, physics, player, recipe, trade, user, world,
};
pub use eternal_resources as resources;
pub use eternal_resources::assets;
pub use eternal_text::{chat_component, lang, text_span};
pub use eternal_world::position;

/// The network layer's game state the renderer reads.
pub mod net {
    pub use eternal_game::net::*;
}

/// Helpers shared by unit tests.
#[cfg(test)]
pub mod test_util {
    pub use eternal_resources::test_util::*;
}
