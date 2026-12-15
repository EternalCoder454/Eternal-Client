//! Eternal: reuses the shadow map when nothing it shows has changed.
//!
//! The map is a box on a fixed grid in light space, drawn from the terrain
//! around the eye. A frame whose box lands on the same grid cell, under the
//! same light, over the same terrain and wind, would draw the same depths, so
//! the map is kept and sampled with the cached matrix moved to the new eye.
//! The map holds terrain and moving blocks only, so entities need no care.
//! Clean-room, GPL-3.0-or-later.

use glam::{DVec3, Mat4, Vec3};

use super::settings::ShadowUpdates;
use super::shadow::LightMatrices;

static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Called whenever a terrain mesh is uploaded or dropped.
pub fn bump_revision() {
    REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The terrain meshes' revision.
pub fn revision() -> u64 {
    REVISION.load(std::sync::atomic::Ordering::Relaxed)
}

/// How far the light may turn before the map is redrawn, as the distance
/// between the unit vectors (about 0.03 degrees).
const LIGHT_EPSILON: f32 = 5.0e-4;
/// The farthest the eye may drift from a map's centre, in blocks, before
/// even Half Rate redraws.
const HALF_RATE_DRIFT: f64 = 2.0;

/// What the map was last drawn from.
struct Drawn {
    light: Vec3,
    eye: DVec3,
    cell: (i64, i64),
    size: u32,
    distance: f32,
    revision: u64,
    moving: bool,
    seconds: f32,
    waving: bool,
    view_proj: Mat4,
    /// Frames since the redraw.
    age: u32,
}

/// What the frame's shadow pass does.
#[derive(Clone, Copy)]
pub struct Plan {
    /// Draw the map; `None` keeps it as it is.
    pub reuse: Option<Mat4>,
    /// The matrix the lighting samples the map with.
    pub sample: Mat4,
}

#[derive(Default)]
pub struct ShadowCache {
    drawn: Option<Drawn>,
    /// Counters for `ETERNAL_SHADOW_STATS`, for the frames that planned.
    pub redraws: u64,
    pub reuses: u64,
}

/// The frame's facts that decide a reuse.
pub struct Facts {
    pub mode: ShadowUpdates,
    pub light: Vec3,
    pub eye: DVec3,
    pub size: u32,
    pub distance: f32,
    /// Bumps whenever a terrain mesh changed.
    pub revision: u64,
    /// Moving blocks (pistons, falling blocks) are in the map this frame.
    pub moving: bool,
    pub seconds: f32,
    pub waving: bool,
}

impl ShadowCache {
    /// Forgets the map's contents (shadows off, another dimension).
    pub fn invalidate(&mut self) {
        self.drawn = None;
    }

    /// Decides this frame; `matrices` are the light's for `facts.eye`.
    pub fn plan(&mut self, facts: &Facts, matrices: &LightMatrices) -> Plan {
        let fresh = Plan {
            reuse: None,
            sample: matrices.view_proj,
        };
        if facts.mode == ShadowUpdates::EveryFrame {
            self.drawn = None;
            return fresh;
        }
        let reuse = self.drawn.as_mut().and_then(|d| {
            let same_map = d.size == facts.size
                && d.distance == facts.distance
                && d.revision == facts.revision
                && !facts.moving
                && !d.moving
                && (d.light - facts.light).length() <= LIGHT_EPSILON;
            // Foliage waves with the game's tick clock.
            let same_wind = !facts.waving || (d.waving && d.seconds == facts.seconds);
            if !same_map || !same_wind {
                return None;
            }
            let same_view = d.cell == matrices.cell;
            let drift = (facts.eye - d.eye).length();
            let half =
                facts.mode == ShadowUpdates::HalfRate && d.age == 0 && drift <= HALF_RATE_DRIFT;
            // Same texel across the light but far along it (flying up at
            // noon) would leave the map's depth range behind.
            if drift > HALF_RATE_DRIFT || !(same_view || half) {
                return None;
            }
            // The cached matrix reads eye-relative positions from the old
            // eye; a point seen from the new one is `delta` away.
            let delta = (facts.eye - d.eye).as_vec3();
            d.age += 1;
            Some(d.view_proj * Mat4::from_translation(delta))
        });
        match reuse {
            Some(sample) => {
                self.reuses += 1;
                Plan {
                    reuse: Some(sample),
                    sample,
                }
            }
            None => {
                self.redraws += 1;
                self.drawn = Some(Drawn {
                    light: facts.light,
                    eye: facts.eye,
                    cell: matrices.cell,
                    size: facts.size,
                    distance: facts.distance,
                    revision: facts.revision,
                    moving: facts.moving,
                    seconds: facts.seconds,
                    waving: facts.waving,
                    view_proj: matrices.view_proj,
                    age: 0,
                });
                fresh
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::native_shader::shadow::light_matrices;

    fn facts(mode: ShadowUpdates, eye: DVec3) -> Facts {
        Facts {
            mode,
            light: Vec3::new(0.3, 0.9, 0.3).normalize(),
            eye,
            size: 2048,
            distance: 128.0,
            revision: 1,
            moving: false,
            seconds: 5.0,
            waving: false,
        }
    }

    fn plan(cache: &mut ShadowCache, f: &Facts) -> Plan {
        let m = light_matrices(f.light, f.eye, f.size, f.distance);
        cache.plan(f, &m)
    }

    #[test]
    fn every_frame_always_draws() {
        let mut c = ShadowCache::default();
        let f = facts(ShadowUpdates::EveryFrame, DVec3::new(10.0, 70.0, 10.0));
        assert!(plan(&mut c, &f).reuse.is_none());
        assert!(plan(&mut c, &f).reuse.is_none());
    }

    #[test]
    fn smart_reuses_a_still_view_and_redraws_on_changes() {
        let mut c = ShadowCache::default();
        let mut f = facts(ShadowUpdates::Smart, DVec3::new(10.0, 70.0, 10.0));
        assert!(plan(&mut c, &f).reuse.is_none());
        assert!(plan(&mut c, &f).reuse.is_some());
        f.revision = 2;
        assert!(plan(&mut c, &f).reuse.is_none());
        assert!(plan(&mut c, &f).reuse.is_some());
        f.moving = true;
        assert!(plan(&mut c, &f).reuse.is_none());
        f.moving = false;
        assert!(plan(&mut c, &f).reuse.is_none());
        f.light = Vec3::new(0.31, 0.9, 0.3).normalize();
        assert!(plan(&mut c, &f).reuse.is_none());
        f.eye += DVec3::new(5.0, 0.0, 0.0);
        assert!(plan(&mut c, &f).reuse.is_none());
    }

    #[test]
    fn a_reused_map_keeps_world_points_where_they_were() {
        let mut c = ShadowCache::default();
        let mut f = facts(ShadowUpdates::Smart, DVec3::new(10.0, 70.0, 10.0));
        let first = plan(&mut c, &f).sample;
        // Move along the light's own axis: the cell stays and the depth
        // reference slides, which the translated matrix must absorb.
        f.eye += f.light.as_dvec3() * 0.7;
        let second = plan(&mut c, &f);
        assert!(second.reuse.is_some());
        let world = DVec3::new(20.0, 65.0, 3.0);
        let eye0 = DVec3::new(10.0, 70.0, 10.0);
        let a = first.project_point3((world - eye0).as_vec3());
        let b = second.sample.project_point3((world - f.eye).as_vec3());
        assert!((a - b).length() < 1e-4, "{a} {b}");
    }

    #[test]
    fn flying_along_the_light_redraws_past_the_drift_limit() {
        let mut c = ShadowCache::default();
        let mut f = facts(ShadowUpdates::Smart, DVec3::new(10.0, 70.0, 10.0));
        assert!(plan(&mut c, &f).reuse.is_none());
        f.eye += f.light.as_dvec3() * 1.5;
        assert!(plan(&mut c, &f).reuse.is_some());
        f.eye += f.light.as_dvec3() * 1.5;
        assert!(plan(&mut c, &f).reuse.is_none());
    }

    #[test]
    fn waving_foliage_redraws_each_tick() {
        let mut c = ShadowCache::default();
        let mut f = facts(ShadowUpdates::Smart, DVec3::new(10.0, 70.0, 10.0));
        f.waving = true;
        plan(&mut c, &f);
        assert!(plan(&mut c, &f).reuse.is_some());
        f.seconds += 0.05;
        assert!(plan(&mut c, &f).reuse.is_none());
    }

    #[test]
    fn half_rate_skips_every_other_frame_while_drifting() {
        let mut c = ShadowCache::default();
        let mut f = facts(ShadowUpdates::HalfRate, DVec3::new(10.0, 70.0, 10.0));
        assert!(plan(&mut c, &f).reuse.is_none());
        f.eye += DVec3::new(0.0, 0.0, 1.0);
        assert!(plan(&mut c, &f).reuse.is_some());
        f.eye += DVec3::new(0.0, 0.0, 1.0);
        assert!(plan(&mut c, &f).reuse.is_none());
    }
}
