//! Eternal: a model's variables, settled on first sight.
//!
//! Fresh Animations keeps smoothed copies of an entity's height, speed and
//! turn in `var.*` (`verti_drag`, `speed_drag`, `t_land`, `fall_amp`...)
//! and snaps them to the entity only while `age < 9`, that is for an entity
//! that has just spawned. Our variables start at 0, so a model first
//! evaluated later than that (the local player the first time the camera
//! goes to third person, a mob that was out of sight, anyone back after
//! seconds off screen) began from 0: `verti_drag - pos_y` read as a huge
//! vertical speed, `t_land` at 0 played a landing squash, and jumps came out
//! doubled or flat, for about a second. Before the first drawn frame the
//! steps are now run through [`PASSES`] quiet frames of the same inputs, so
//! every smoothed value has caught up with where the entity really is.

use std::time::Duration;

/// Quiet frames to run: 1.2 s, past every smoothing the packs use; few and
/// long, as a crowd coming into view settles all at once.
pub const PASSES: usize = 12;
/// The `frame_time` of a quiet frame, in seconds.
pub const STEP: f32 = 0.1;
/// An entity not drawn for this long starts over, as a new one does.
const STALE: Duration = Duration::from_secs(2);
/// The pack's own spawn handling covers an entity this young.
const SPAWN_TICKS: f32 = 9.0;

/// Whether variables last used `idle` ago (`None`: never) need settling for
/// an entity of `age` ticks.
pub fn needed(idle: Option<Duration>, age: f32) -> bool {
    age >= SPAWN_TICKS && idle.is_none_or(|d| d > STALE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settles_new_and_long_hidden_models_only() {
        assert!(needed(None, 100.0));
        assert!(needed(Some(Duration::from_secs(5)), 100.0));
        assert!(!needed(Some(Duration::from_millis(50)), 100.0));
        // A fresh spawn is the pack's to handle.
        assert!(!needed(None, 3.0));
    }
}
