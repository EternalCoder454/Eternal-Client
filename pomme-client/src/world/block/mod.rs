//! Block state data and shared runtime rules. The state tables, shapes and
//! per-state rules live in `eternal-world` (Eternal, 2026-12-15 crate
//! split); models, item models, custom item textures and the session
//! registry stay here.

pub use eternal_world::block::*;

pub(crate) mod block_registry;
// Eternal: custom item textures (OptiFine's CIT format).
pub mod cit;
mod flow;
// Eternal: shulker box, banner, conduit and statue item meshes.
pub mod item_model;
pub mod json_bundle;
pub mod model;
pub mod render_assets;
mod special_items;

pub use block_registry::Block;
pub(crate) use flow::fluid_flow;
