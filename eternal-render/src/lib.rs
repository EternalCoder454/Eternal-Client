//! Eternal Client's renderer (Eternal, 2026-12-15 crate split): the
//! Vulkan pipelines for the world, entities, items, text, menus and shader
//! packs.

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
