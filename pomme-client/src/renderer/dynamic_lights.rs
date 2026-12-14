//! Eternal: Dynamic Lights. A held torch, a dropped glowstone or a burning
//! mob lights its surroundings, as the LambDynamicLights mod does, but done
//! in the shaders: each frame the nearest sources are uploaded in the camera
//! uniform, and the terrain and entity vertex shaders raise their block light
//! to `source level - distance` (`dyn_light.glsl`). Nothing is re-lit or
//! re-meshed, and the world's light data is untouched. Our own
//! implementation of the behaviour only.

use bytemuck::{Pod, Zeroable};
use glam::DVec3;

/// How many sources the shaders loop over (`dyn_lights` in
/// `camera_ubo.glsl`).
pub const MAX_LIGHTS: usize = 64;

/// A source farther than this from the camera can't reach anything drawn
/// near it, and is dropped before the cap.
const MAX_RANGE: f64 = 160.0;

/// The Dynamic Lights option.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DynamicLightMode {
    Off,
    /// Other sources' positions refresh twice a second; the local player's
    /// own light follows every frame.
    Fast,
    /// Every source follows every frame.
    #[default]
    Fancy,
}

impl DynamicLightMode {
    pub fn from_index(index: u8) -> Self {
        match index {
            0 => Self::Off,
            1 => Self::Fast,
            _ => Self::Fancy,
        }
    }

    pub fn index(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Fast => 1,
            Self::Fancy => 2,
        }
    }

    pub fn next(self) -> Self {
        Self::from_index((self.index() + 1) % 3)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Fast => "Fast",
            Self::Fancy => "Fancy",
        }
    }
}

/// One light: a world position and a block light level, 1..=15.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub position: DVec3,
    pub level: f32,
}

/// The camera uniform's tail. `info.x` is the count; each light is the
/// position relative to the render anchor (like every other uploaded
/// position) with its level in `w`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct DynamicLights {
    pub info: [f32; 4],
    pub lights: [[f32; 4]; MAX_LIGHTS],
}

impl Default for DynamicLights {
    fn default() -> Self {
        Self::zeroed()
    }
}

impl DynamicLights {
    /// The nearest [`MAX_LIGHTS`] of `sources` to `camera`, as offsets from
    /// `anchor`.
    pub fn new(sources: &[Source], camera: DVec3, anchor: DVec3) -> Self {
        let in_range = |s: &&Source| {
            s.level > 0.0 && (s.position - camera).length_squared() <= MAX_RANGE * MAX_RANGE
        };
        let mut out = Self::zeroed();
        let mut put = |n: usize, s: &Source| {
            let rel = (s.position - anchor).as_vec3();
            out.lights[n] = [rel.x, rel.y, rel.z, s.level];
        };
        let count = if sources.len() <= MAX_LIGHTS {
            // The usual case allocates nothing.
            let mut n = 0;
            for s in sources.iter().filter(in_range) {
                put(n, s);
                n += 1;
            }
            n
        } else {
            let mut near: Vec<(f64, &Source)> = sources
                .iter()
                .filter(in_range)
                .map(|s| ((s.position - camera).length_squared(), s))
                .collect();
            if near.len() > MAX_LIGHTS {
                near.select_nth_unstable_by(MAX_LIGHTS, |a, b| a.0.total_cmp(&b.0));
                near.truncate(MAX_LIGHTS);
            }
            for (n, (_, s)) in near.iter().enumerate() {
                put(n, s);
            }
            near.len()
        };
        out.info[0] = count as f32;
        out
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.info[0] as usize
    }
}

impl super::Renderer {
    /// This frame's light sources (empty for none): the nearest are uploaded
    /// with the camera uniform.
    pub fn set_dynamic_lights(&mut self, sources: &[Source]) {
        self.dynamic_lights =
            DynamicLights::new(sources, self.camera_render_position(), self.camera_anchor());
    }
}

/// The block light level (0..15) the shaders give a point `distance` blocks
/// from a source of `level`: the level falls by one a block.
#[cfg(test)]
pub fn level_at(level: f32, distance: f32) -> f32 {
    (level - distance).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_falls_one_level_a_block() {
        assert_eq!(level_at(14.0, 0.0), 14.0);
        assert_eq!(level_at(14.0, 4.0), 10.0);
        assert_eq!(level_at(14.0, 20.0), 0.0);
    }

    #[test]
    fn keeps_the_nearest_sources_past_the_cap() {
        let sources: Vec<Source> = (0..100)
            .map(|i| Source {
                position: DVec3::new(i as f64, 0.0, 0.0),
                level: 10.0,
            })
            .collect();
        let lights = DynamicLights::new(&sources, DVec3::ZERO, DVec3::ZERO);
        assert_eq!(lights.count(), MAX_LIGHTS);
        assert!(
            lights.lights[..MAX_LIGHTS]
                .iter()
                .all(|l| l[0] < MAX_LIGHTS as f32)
        );
    }

    #[test]
    fn positions_are_anchor_relative_and_far_sources_dropped() {
        let sources = [
            Source {
                position: DVec3::new(1000.0, 64.0, 1000.0),
                level: 15.0,
            },
            Source {
                position: DVec3::new(5000.0, 64.0, 5000.0),
                level: 15.0,
            },
        ];
        let camera = DVec3::new(1002.0, 64.0, 1000.0);
        let lights = DynamicLights::new(&sources, camera, DVec3::new(1000.0, 0.0, 1000.0));
        assert_eq!(lights.count(), 1);
        assert_eq!(lights.lights[0], [0.0, 64.0, 0.0, 15.0]);
    }

    #[test]
    fn modes_cycle() {
        assert_eq!(DynamicLightMode::Fancy.next(), DynamicLightMode::Off);
        assert_eq!(DynamicLightMode::from_index(1), DynamicLightMode::Fast);
        assert_eq!(DynamicLightMode::default(), DynamicLightMode::Fancy);
    }
}
