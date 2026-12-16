//! Terrain rendering (Eternal: from the client's `renderer/`, 2026-12-15
//! crate split): the block atlas and its animations, chunk meshing and the
//! GPU chunk buffers, distant terrain, and the render helpers they share.

pub mod chunk;
pub mod custom_anim;
pub mod distant;
pub mod packing;
pub(crate) mod shader;
pub mod util;

pub(crate) use eternal_rhi as rhi;
pub use eternal_rhi::MAX_FRAMES_IN_FLIGHT;
