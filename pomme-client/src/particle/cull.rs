//! Eternal: particles outside the camera's view build no quad. Vanilla 26.4
//! culls quad particles by their centre point (`QuadParticleGroup` calls
//! `Frustum.pointInFrustum(x, y, z)`; the item pickup and elder guardian
//! groups don't cull). Here a sphere around the billboard is tested instead,
//! which is only ever wider than what is drawn, so this keeps every particle
//! vanilla draws and a few at the edge it would drop.

use glam::Vec3;

use super::*;

/// The view a frame's particles are tested against.
#[derive(Clone, Copy)]
pub struct ViewCull<'a> {
    /// The camera's frustum planes, eye-relative (`Camera::frustum_planes`).
    pub planes: &'a [[f32; 4]; 6],
    /// The eye relative to the render anchor, which quad positions are
    /// relative to.
    pub eye: Vec3,
}

impl ViewCull<'_> {
    /// Whether a sphere at `pos` (anchor-relative) of `radius` touches the
    /// frustum.
    #[inline]
    fn sees(&self, pos: Vec3, radius: f32) -> bool {
        let q = pos - self.eye;
        self.planes
            .iter()
            .all(|p| p[0] * q.x + p[1] * q.y + p[2] * q.z + p[3] >= -radius)
    }
}

impl Particle {
    /// Whether the particle's quad can be on screen. A quad spans twice its
    /// size, so its corners are within size * sqrt(2) of the centre; the pad
    /// absorbs f32 rounding.
    #[inline]
    pub(super) fn in_view(&self, partial_tick: f32, anchor: DVec3, cull: &ViewCull) -> bool {
        // `FlyTowardsPositionParticle` starts far from where it flies to;
        // vanilla culls it by its centre like the rest, but it is rare
        // enough that keeping it costs nothing.
        if matches!(self.kind, Kind::Nautilus) {
            return true;
        }
        let pos = (self.prev_pos.lerp(self.pos, f64::from(partial_tick)) - anchor).as_vec3();
        cull.sees(pos, self.quad_size(partial_tick) * 1.5 + 0.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks down +Z: the left, right, bottom and top planes at 45 degrees,
    /// near and far.
    fn planes() -> [[f32; 4]; 6] {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        [
            [s, 0.0, s, 0.0],
            [-s, 0.0, s, 0.0],
            [0.0, s, s, 0.0],
            [0.0, -s, s, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, -1.0, 100.0],
        ]
    }

    #[test]
    fn only_particles_near_the_view_are_kept() {
        let planes = planes();
        let cull = ViewCull {
            planes: &planes,
            eye: Vec3::ZERO,
        };
        assert!(cull.sees(Vec3::new(0.0, 0.0, 10.0), 0.1));
        assert!(!cull.sees(Vec3::new(0.0, 0.0, -10.0), 0.1));
        assert!(!cull.sees(Vec3::new(30.0, 0.0, 10.0), 0.1));
        // Its quad reaches in from the side.
        assert!(cull.sees(Vec3::new(10.5, 0.0, 10.0), 1.0));
        // The eye offset moves the view with it.
        let moved = ViewCull {
            planes: &planes,
            eye: Vec3::new(0.0, 0.0, 20.0),
        };
        assert!(!moved.sees(Vec3::new(0.0, 0.0, 10.0), 0.1));
    }
}
