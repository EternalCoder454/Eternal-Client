//! Eternal: Video Settings' view options, read by the renderer as it draws:
//! Entity Distance, Weather Radius and Cloud Range.

use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

/// Vanilla's Entity Distance range, as a scale.
pub const ENTITY_DISTANCE_RANGE: (f32, f32) = (0.5, 5.0);
/// Vanilla's Weather Radius range, in blocks; the most is the default.
pub const WEATHER_RADIUS_RANGE: (i32, i32) =
    (3, crate::renderer::pipelines::weather::WEATHER_RADIUS);
/// Cloud Range's least, in chunks. Its most is as far as the far plane's
/// floor lets clouds go ([`max_cloud_range`]).
pub const MIN_CLOUD_RANGE: i32 = 2;

static ENTITY_DISTANCE: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0
static WEATHER_RADIUS: AtomicI32 = AtomicI32::new(WEATHER_RADIUS_RANGE.1);
static CLOUD_RANGE: AtomicI32 = AtomicI32::new(i32::MAX);

/// The most Cloud Range, in chunks.
pub fn max_cloud_range() -> i32 {
    (crate::renderer::camera::MIN_FAR * 0.96 / 16.0) as i32
}

/// How far entities draw, as a scale of vanilla's distances.
pub fn entity_distance() -> f32 {
    f32::from_bits(ENTITY_DISTANCE.load(Ordering::Relaxed))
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
    let (lo, hi) = ENTITY_DISTANCE_RANGE;
    ENTITY_DISTANCE.store(entity_distance.clamp(lo, hi).to_bits(), Ordering::Relaxed);
    let (lo, hi) = WEATHER_RADIUS_RANGE;
    WEATHER_RADIUS.store(weather_radius.clamp(lo, hi), Ordering::Relaxed);
    CLOUD_RANGE.store(cloud_range, Ordering::Relaxed);
}
