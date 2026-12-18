//! A player's cape sway: vanilla `ClientAvatarState`'s trailing cloak point
//! and walk bob, and `AvatarRenderer.extractCapeState`, which turns them into
//! the angles `PlayerCapeModel.setupAnim` reads.

use glam::DVec3;
use pomme_registry::builtin::EntityKind;

/// Eternal: whether `kind` has a cloak to sway: vanilla's avatars (players
/// and mannequins, `AvatarRenderer`), whose cloak alone is ticked and whose
/// cape alone is drawn. Any other kind's [`Cloak::cape_state`] is never read.
pub fn has_cape(kind: EntityKind) -> bool {
    matches!(kind, EntityKind::Player | EntityKind::Mannequin)
}

/// Vanilla `ClientAvatarState`'s cloak and bob fields.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cloak {
    pos: DVec3,
    prev: DVec3,
    bob: f32,
    prev_bob: f32,
    walk_dist: f32,
    prev_walk_dist: f32,
}

/// The angles `PlayerCapeModel.setupAnim` reads, in degrees
/// (`AvatarRenderState.capeFlap`, `capeLean`, `capeLean2`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CapeState {
    pub flap: f32,
    pub lean: f32,
    pub lean2: f32,
}

impl Cloak {
    /// `ClientAvatarState.tick` (its `moveCloak`): the cloak point trails the
    /// player by a quarter of the gap each tick, and snaps over more than ten
    /// blocks on an axis.
    pub fn tick(&mut self, position: DVec3) {
        self.prev_walk_dist = self.walk_dist;
        self.prev = self.pos;
        let gap = position - self.pos;
        let axis = |gap: f64, pos: &mut f64, prev: &mut f64, to: f64| {
            if !(-10.0..=10.0).contains(&gap) {
                *pos = to;
                *prev = to;
            } else {
                *pos += gap * 0.25;
            }
        };
        axis(gap.x, &mut self.pos.x, &mut self.prev.x, position.x);
        axis(gap.y, &mut self.pos.y, &mut self.prev.y, position.y);
        axis(gap.z, &mut self.pos.z, &mut self.prev.z, position.z);
    }

    /// `AbstractClientPlayer.updateBob`: eases toward the horizontal speed
    /// (at most 0.1) while standing on the ground, else toward 0.
    pub fn update_bob(&mut self, velocity: DVec3, grounded: bool) {
        let target = if grounded {
            (velocity.x.hypot(velocity.z) as f32).min(0.1)
        } else {
            0.0
        };
        self.prev_bob = self.bob;
        self.bob += (target - self.bob) * 0.4;
    }

    /// `AbstractClientPlayer.rideTick`'s `resetBob`.
    pub fn reset_bob(&mut self) {
        self.bob = 0.0;
        self.prev_bob = 0.0;
    }

    /// `ClientAvatarState.addWalkDistance`.
    pub fn add_walk_distance(&mut self, distance: f32) {
        self.walk_dist += distance;
    }

    /// `AvatarRenderer.extractCapeState`: the cloak point's lag behind the
    /// player, seen from the body's facing, as flap and lean angles. A
    /// glide (`fall_flying_scale` 1) takes the forward lean away.
    pub fn cape_state(
        &self,
        partial: f32,
        prev_position: DVec3,
        position: DVec3,
        body_y_rot_deg: f32,
        fall_flying_scale: f32,
    ) -> CapeState {
        let t = f64::from(partial);
        let lag = self.prev.lerp(self.pos, t) - prev_position.lerp(position, t);
        let yaw = body_y_rot_deg.to_radians();
        let (sin, cos) = (f64::from(yaw.sin()), f64::from(-yaw.cos()));
        let mut flap = (lag.y as f32 * 10.0).clamp(-6.0, 32.0);
        let mut lean = (lag.x * sin + lag.z * cos) as f32 * 100.0;
        lean = (lean * (1.0 - fall_flying_scale)).clamp(0.0, 150.0);
        let lean2 = ((lag.x * cos - lag.z * sin) as f32 * 100.0).clamp(-20.0, 20.0);
        let bob = self.prev_bob + (self.bob - self.prev_bob) * partial;
        let walk = self.prev_walk_dist + (self.walk_dist - self.prev_walk_dist) * partial;
        flap += (walk * 6.0).sin() * 32.0 * bob;
        CapeState { flap, lean, lean2 }
    }
}

/// `LivingEntityRenderState.fallFlyingScale`: how far into a glide the
/// entity is, 0 to 1 over its first ten ticks.
pub fn fall_flying_scale(fall_fly_ticks: f32) -> f32 {
    (fall_fly_ticks * fall_fly_ticks / 100.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_avatars_have_capes() {
        assert!(has_cape(EntityKind::Player));
        assert!(has_cape(EntityKind::Mannequin));
        assert!(!has_cape(EntityKind::Zombie));
        assert!(!has_cape(EntityKind::ArmorStand));
    }

    #[test]
    fn the_cloak_trails_by_a_quarter_and_snaps_far_moves() {
        let mut cloak = Cloak::default();
        cloak.tick(DVec3::new(4.0, 0.0, 0.0));
        assert_eq!(cloak.pos.x, 1.0);
        cloak.tick(DVec3::new(40.0, 0.0, 0.0));
        assert_eq!((cloak.pos.x, cloak.prev.x), (40.0, 40.0));
    }

    #[test]
    fn a_player_walking_forward_leans_the_cape_back() {
        // Facing south (yaw 0), the cloak point left behind to the north.
        let mut cloak = Cloak::default();
        cloak.tick(DVec3::ZERO);
        cloak.tick(DVec3::ZERO);
        let here = DVec3::new(0.0, 0.0, 0.5);
        let state = cloak.cape_state(1.0, here, here, 0.0, 0.0);
        assert!((state.lean - 50.0).abs() < 1e-3, "{state:?}");
        assert_eq!(state.lean2, 0.0);
        // Gliding takes the lean away.
        assert_eq!(cloak.cape_state(1.0, here, here, 0.0, 1.0).lean, 0.0);
    }
}
