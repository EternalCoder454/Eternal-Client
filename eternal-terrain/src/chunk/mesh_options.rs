//! Eternal: Video Settings' mesh options. Workers read them as they mesh;
//! when one changes every column meshes again
//! (`GameState::apply_mesh_options`).

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

/// The widest Biome Blend, vanilla's 15x15.
pub const MAX_BIOME_BLEND: i32 = 7;

static SMOOTH_LIGHTING: AtomicBool = AtomicBool::new(true);
static FAST_LEAVES: AtomicBool = AtomicBool::new(false);
static BIOME_BLEND: AtomicI32 = AtomicI32::new(2);

/// Smooth lighting (ambient occlusion) where a model allows it.
pub fn smooth_lighting() -> bool {
    SMOOTH_LIGHTING.load(Ordering::Relaxed)
}

/// Leaves drawn opaque, their faces against each other culled (vanilla's
/// Fast leaves).
pub fn fast_leaves() -> bool {
    FAST_LEAVES.load(Ordering::Relaxed)
}

/// How many blocks around each tint is averaged over: 0 is none, 2 is
/// vanilla's default 5x5.
pub fn biome_blend() -> i32 {
    BIOME_BLEND.load(Ordering::Relaxed)
}

/// Sets them all; true when any changed.
pub fn set(smooth_lighting: bool, fast_leaves: bool, biome_blend: i32) -> bool {
    let blend = biome_blend.clamp(0, MAX_BIOME_BLEND);
    let changed = SMOOTH_LIGHTING.swap(smooth_lighting, Ordering::Relaxed) != smooth_lighting;
    let changed = (FAST_LEAVES.swap(fast_leaves, Ordering::Relaxed) != fast_leaves) | changed;
    (BIOME_BLEND.swap(blend, Ordering::Relaxed) != blend) | changed
}
