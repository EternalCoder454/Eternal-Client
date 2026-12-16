//! Distant terrain: every chunk seen, kept as sections at five levels of
//! detail (on disk too, per server or world) and drawn past the loaded
//! ones from models baked per block state, the GPU choosing each frame
//! which sections to draw. A Pomme-only system; the game has
//! nothing like it.
// TODO: shader packs, and dimensions without sky light (a cave roof would
// cover them). Eternal: generation beyond what's been seen is `pregen`.

pub mod bakery;
pub mod build;
pub mod colors;
pub mod gpu;
pub mod models;
pub mod nodes;
pub mod pregen;
pub mod regions;
pub mod scan;
pub mod section;
pub mod voxel;
pub mod worker;
pub mod world;
// Eternal: which world of a server a distant cache belongs to.
pub mod world_key;
