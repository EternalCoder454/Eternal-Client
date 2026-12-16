//! Eternal: Video Settings' view options, read by the renderer as it draws:
//! Entity Distance, Weather Radius and Cloud Range.

use std::sync::atomic::{AtomicI32, Ordering};

// Eternal: Entity Distance is in `eternal_game::entity::view_distance`
// (2026-12-15 crate split), which the entities read.
pub use crate::entity::view_distance::entity_distance;
/// Vanilla's Weather Radius range, in blocks; the most is the default.
pub const WEATHER_RADIUS_RANGE: (i32, i32) =
    (3, crate::renderer::pipelines::weather::WEATHER_RADIUS);
/// Cloud Range's least, in chunks. Its most is as far as the far plane's
/// floor lets clouds go ([`max_cloud_range`]).
pub const MIN_CLOUD_RANGE: i32 = 2;

static WEATHER_RADIUS: AtomicI32 = AtomicI32::new(WEATHER_RADIUS_RANGE.1);
static CLOUD_RANGE: AtomicI32 = AtomicI32::new(i32::MAX);

/// The most Cloud Range, in chunks.
pub fn max_cloud_range() -> i32 {
    (crate::renderer::camera::MIN_FAR * 0.96 / 16.0) as i32
}

/// The rain and snow radius, in blocks.
pub fn weather_radius() -> i32 {
    WEATHER_RADIUS.load(Ordering::Relaxed)
}

/// How far clouds reach, in blocks.
pub fn cloud_reach_blocks() -> f32 {
    let chunks = CLOUD_RANGE
        .load(Ordering::Relaxed)
        .clamp(MIN_CLOUD_RANGE, max_cloud_range());
    (chunks * 16) as f32
}

/// Sets them all, each clamped to its range.
pub fn set(entity_distance: f32, weather_radius: i32, cloud_range: i32) {
    eternal_game::entity::view_distance::set_entity_distance(entity_distance);
    let (lo, hi) = WEATHER_RADIUS_RANGE;
    WEATHER_RADIUS.store(weather_radius.clamp(lo, hi), Ordering::Relaxed);
    CLOUD_RANGE.store(cloud_range, Ordering::Relaxed);
}
