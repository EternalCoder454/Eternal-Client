//! Block state data and shared runtime rules. The state tables, shapes and
//! per-state rules live in `eternal-world`, and model baking (block and item
//! models, custom item textures) in `eternal-bake` (Eternal, 2026-12-15
//! crate split); the session registry and fluid flow stay here.

// Eternal: in eternal-bake (2026-12-15 crate split).
pub use eternal_bake::{cit, item_model, model, render_assets};
pub use eternal_world::block::*;

pub(crate) mod block_registry;
mod flow;

pub use block_registry::Block;
pub(crate) use flow::fluid_flow;
