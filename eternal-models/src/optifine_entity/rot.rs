//! Eternal: `rot_x` / `rot_y` as Fresh Animations reads them.
//!
//! OptiFine's expressions take the entity's rotation in radians, and Fresh
//! Animations measures how fast it turns by subtracting a smoothed copy of
//! `rot_y` from `rot_y` (`todeg(yaw_speed)/45`, `clamp(yaw_speed*3, -1, 1)`).
//! Degrees saturate that on every frame, and a value that wraps at ±180
//! turns one frame of it into a full revolution: the model twitched
//! violently whenever the player turned. So `rot_y` is radians and
//! continuous: each entity's angle keeps accumulating past a wrap.

use std::collections::HashMap;
use std::sync::Mutex;

/// Per entity: the last angle given (degrees, wrapped) and the continuous
/// one (degrees). Eternal: split by entity over [`SHARDS`] locks, as the
/// posing threads each take one for every entity they pose: under one, a
/// busy hub's eight spent a tenth of their time waiting on each other.
static YAW: [Mutex<Option<HashMap<i32, (f32, f32)>>>; SHARDS] =
    [const { Mutex::new(None) }; SHARDS];

const SHARDS: usize = 64;

/// Entities a shard remembers before it starts over (1024 in all, as one
/// map kept before).
const SHARD_CAP: usize = 1024 / SHARDS;

/// The continuous angle after `deg`, from the previous one: the step taken is
/// the shortest way round.
pub fn unwrap_step(prev_input: f32, prev_out: f32, deg: f32) -> f32 {
    let mut d = (deg - prev_input) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    prev_out + d
}

/// Entity `id`'s `rot_y` in radians, continuous across the ±180 wrap.
pub fn rot_y_radians(id: i32, deg: f32) -> f32 {
    let mut guard = YAW[id.rem_euclid(SHARDS as i32) as usize]
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() > SHARD_CAP && !map.contains_key(&id) {
        map.clear();
    }
    let slot = map.entry(id).or_insert((deg, deg));
    slot.1 = unwrap_step(slot.0, slot.1, deg);
    slot.0 = deg;
    slot.1.to_radians()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_the_wrap_is_a_small_step() {
        let a = unwrap_step(179.0, 179.0, -179.0);
        assert!((a - 181.0).abs() < 1e-3, "{a}");
        let b = unwrap_step(-179.0, -179.0, 179.0);
        assert!((b + 181.0).abs() < 1e-3, "{b}");
    }

    #[test]
    fn rot_y_is_radians_and_keeps_counting() {
        let id = 987_654;
        let first = rot_y_radians(id, 170.0);
        assert!((first - 170f32.to_radians()).abs() < 1e-4);
        let over = rot_y_radians(id, -170.0);
        assert!((over - 190f32.to_radians()).abs() < 1e-4, "{over}");
        // Asked twice in a frame it stays put.
        assert!((rot_y_radians(id, -170.0) - over).abs() < 1e-6);
    }
}
