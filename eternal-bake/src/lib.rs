//! Baking a resource pack's block and item models (Eternal: from the
//! client's `world/block`, 2026-12-15 crate split): block state variants
//! and multiparts, item definitions and their trees, custom item textures
//! (OptiFine CIT), and the biome colormaps the models tint with.

pub mod banner_items;
pub mod cit;
pub mod colormap;
pub mod item_model;
pub mod json_bundle;
pub mod model;
pub mod render_assets;
mod special_items;
