//! OptiFine-format entity models, textures and animations: in
//! `eternal-models` (Eternal, 2026-12-15 crate split) except the choice of
//! an entity's random texture, which reads the game's live state.

pub use eternal_models::optifine_entity::*;

mod living;
pub use living::choose;
