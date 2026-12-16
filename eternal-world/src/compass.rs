//! The compass item model's view of the world (Eternal: from the client's
//! `world/server_state.rs`, 2026-12-15 crate split).

use std::sync::Mutex;

use crate::position::BlockPos;

/// What the compass item model reads, refreshed each frame by the renderer's
/// caller: the spawn to aim at, and where the player stands and faces.
#[derive(Clone, Copy)]
struct CompassView {
    spawn: Option<BlockPos>,
    player: glam::DVec3,
    yaw_deg: f32,
}

static COMPASS: Mutex<CompassView> = Mutex::new(CompassView {
    spawn: None,
    player: glam::DVec3::ZERO,
    yaw_deg: 0.0,
});

pub fn set_compass_view(spawn: Option<BlockPos>, player: glam::DVec3, yaw_deg: f32) {
    if let Ok(mut view) = COMPASS.lock() {
        *view = CompassView {
            spawn,
            player,
            yaw_deg,
        };
    }
}

/// The `compass` property aimed at the world spawn.
pub fn compass_angle() -> f32 {
    let view = *COMPASS.lock().unwrap_or_else(|e| e.into_inner());
    spawn_needle_angle(view.spawn, view.player, view.yaw_deg)
}

/// `CompassItemModelProperty.get` for a target: 0 where vanilla wobbles (no
/// target, or standing on it), else the needle's turn in `0..1`.
pub fn spawn_needle_angle(spawn: Option<BlockPos>, player: glam::DVec3, yaw_deg: f32) -> f32 {
    let Some(spawn) = spawn else { return 0.0 };
    let c = spawn.center();
    // `BlockPos.closerToCenterThan(position, 1e-5)`.
    if c.distance_squared(player) < 1e-10 {
        return 0.0;
    }
    let to_target = (c.z - player.z).atan2(c.x - player.x) - std::f64::consts::FRAC_PI_2;
    let yaw = (f64::from(yaw_deg) / 360.0).rem_euclid(1.0);
    let angle = 0.5 - (yaw - 0.25 - to_target / std::f64::consts::TAU);
    (angle as f32).rem_euclid(1.0)
}
