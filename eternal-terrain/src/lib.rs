//! Terrain rendering (Eternal: from the client's `renderer/`, 2026-12-15
//! crate split): the block atlas and its animations, chunk meshing and the
//! GPU chunk buffers, distant terrain, and the render helpers they share.
//!
//! How to add:
//! - **A block's meshing rule**: `chunk/` (the mesher and its quad records).
//! - **An atlas animation**: `custom_anim/`.
//! - **Distant terrain work**: `distant/` (`gpu.rs` holds the GPU stores).
//!
//! Test with `cargo test -p eternal-terrain`, then `tests/ingame/world/`
//! scripts (`distant_*` for distant terrain).

pub mod chunk;
pub mod custom_anim;
pub mod distant;
pub mod packing;
pub(crate) mod shader;
pub mod util;

pub(crate) use eternal_rhi as rhi;
pub use eternal_rhi::MAX_FRAMES_IN_FLIGHT;
