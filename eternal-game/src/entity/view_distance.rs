//! Video Settings' Entity Distance, which decides how far entities draw
//! (Eternal: from the renderer's view options, 2026-12-15 crate split).

use std::sync::atomic::{AtomicU32, Ordering};

/// Vanilla's Entity Distance range, as a scale.
pub const ENTITY_DISTANCE_RANGE: (f32, f32) = (0.5, 5.0);

static ENTITY_DISTANCE: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0

/// How far entities draw, as a scale of vanilla's distances.
pub fn entity_distance() -> f32 {
    f32::from_bits(ENTITY_DISTANCE.load(Ordering::Relaxed))
}

/// Sets it, clamped to [`ENTITY_DISTANCE_RANGE`].
pub fn set_entity_distance(scale: f32) {
    let (lo, hi) = ENTITY_DISTANCE_RANGE;
    ENTITY_DISTANCE.store(scale.clamp(lo, hi).to_bits(), Ordering::Relaxed);
}
