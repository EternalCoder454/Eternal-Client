//! Eternal: the water particles (vanilla `SplashParticle`, `BubbleParticle`)
//! and the lava pop (`LavaParticle`). Our own port of the documented
//! behaviour; each has its own tick, separate from the generic one.

use glam::{DVec3, dvec3};

use super::{Kind, Particle, ParticleSprites};
use crate::physics::aabb::Aabb;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::block::{BlockStateTable, FluidKind};
use crate::world::chunk::ChunkStore;

/// `assets/minecraft/particles/splash.json`.
pub const SPLASH_SPRITES: [&str; 4] = [
    "particle/splash_0",
    "particle/splash_1",
    "particle/splash_2",
    "particle/splash_3",
];

/// `assets/minecraft/particles/bubble.json`'s only texture.
pub const BUBBLE_SPRITE: &str = "particle/bubble";

/// `assets/minecraft/particles/lava.json`'s only texture.
pub const LAVA_SPRITE: &str = "particle/lava";

/// `assets/minecraft/particles/soul_fire_flame.json`'s only texture.
pub const SOUL_FIRE_FLAME_SPRITE: &str = "particle/soul_fire_flame";

/// `Entity.doWaterSplashEffect` and `LivingEntity` water entry: the splash
/// particles' count scales with width. Returns the particles to add as
/// `(is_bubble, position, velocity)`, `surface` being the water's top.
pub fn water_entry_particles(
    x: f64,
    z: f64,
    surface: f64,
    width: f32,
    movement: DVec3,
) -> Vec<(bool, DVec3, DVec3)> {
    let count = |i: usize| (i as f32) < 1.0 + width * 20.0;
    let offset = || (fastrand::f64() * 2.0 - 1.0) * f64::from(width);
    let mut out = Vec::new();
    let mut i = 0;
    while count(i) {
        let (xo, zo) = (offset(), offset());
        out.push((
            true,
            dvec3(x + xo, surface, z + zo),
            dvec3(
                movement.x,
                movement.y - fastrand::f64() * f64::from(0.2_f32),
                movement.z,
            ),
        ));
        i += 1;
    }
    i = 0;
    while count(i) {
        let (xo, zo) = (offset(), offset());
        out.push((false, dvec3(x + xo, surface, z + zo), movement));
        i += 1;
    }
    out
}

impl Particle {
    /// `SplashParticle` as its provider makes it, over `WaterDropParticle`:
    /// a hop of upward speed, and a sideways push when it comes with one.
    pub fn splash(pos: DVec3, velocity: DVec3, frames: &[AtlasRegion; 4]) -> Self {
        let mut vel = Self::jittered_velocity(DVec3::ZERO);
        vel.x *= 0.3;
        vel.y = f64::from(fastrand::f32()) * 0.2 + 0.1;
        vel.z *= 0.3;
        let mut p = Self::base(Kind::Splash, pos, vel);
        p.gravity = f64::from(0.04_f32);
        p.lifetime = (8.0 / (fastrand::f64() * 0.8 + 0.2)) as i32;
        if velocity.y == 0.0 && (velocity.x != 0.0 || velocity.z != 0.0) {
            p.vel = dvec3(velocity.x, velocity.y + 0.1, velocity.z);
        }
        p.set_sprite(&frames[fastrand::usize(0..frames.len())]);
        p
    }

    /// `BubbleParticle`: drifts with a fifth of the spawn velocity.
    pub fn bubble(pos: DVec3, velocity: DVec3, frame: &AtlasRegion) -> Self {
        let jitter = || (fastrand::f64() * 2.0 - 1.0) * 0.02;
        let vel = dvec3(
            velocity.x * 0.2 + jitter(),
            velocity.y * 0.2 + jitter(),
            velocity.z * 0.2 + jitter(),
        );
        let mut p = Self::base(Kind::Bubble, pos, vel);
        p.size *= fastrand::f32() * 0.6 + 0.2;
        p.lifetime = (8.0 / (fastrand::f64() * 0.8 + 0.2)) as i32;
        p.set_sprite(frame);
        p
    }

    /// `LavaParticle` (a lava pop): a fast hop, full bright, shrinking.
    pub fn lava(pos: DVec3, frame: &AtlasRegion) -> Self {
        let mut vel = Self::jittered_velocity(DVec3::ZERO) * 0.8;
        vel.y = f64::from(fastrand::f32()) * 0.4 + 0.05;
        let mut p = Self::base(Kind::Lava, pos, vel);
        p.gravity = f64::from(0.75_f32);
        p.friction = f64::from(0.999_f32);
        p.size *= fastrand::f32() * 2.0 + 0.2;
        p.lifetime = (16.0 / (fastrand::f64() * 0.8 + 0.2)) as i32;
        p.set_sprite(frame);
        p
    }

    /// One tick of [`Kind::Splash`], [`Kind::Bubble`] or [`Kind::Lava`];
    /// a lava pop's smoke goes into `spawned`.
    pub(crate) fn tick_water(
        &mut self,
        chunks: &ChunkStore,
        table: BlockStateTable,
        sprites: &ParticleSprites,
        spawned: &mut Vec<Particle>,
    ) -> bool {
        self.prev_pos = self.pos;
        if self.age >= self.lifetime {
            return false;
        }
        self.age += 1;
        match self.kind {
            Kind::Splash => {
                self.vel.y -= self.gravity;
                self.move_sized(chunks, table, 0.005);
                self.vel *= f64::from(0.98_f32);
                if self.on_ground {
                    if fastrand::f64() < 0.5 {
                        return false;
                    }
                    self.vel.x *= f64::from(0.7_f32);
                    self.vel.z *= f64::from(0.7_f32);
                }
                // Gone once under the surface of the fluid it fell into.
                let (kind, top) = fluid_at(chunks, table, self.pos);
                !(kind != FluidKind::Empty && self.pos.y < top)
            }
            Kind::Bubble => {
                self.vel.y += 0.002;
                self.move_sized(chunks, table, 0.01);
                if fluid_at(chunks, table, self.pos).0 != FluidKind::Water {
                    return false;
                }
                self.vel *= f64::from(0.85_f32);
                true
            }
            _ => {
                // `LavaParticle.tick`: a trail of smoke from where it is,
                // thinning out as it ages.
                if fastrand::f32() > self.age as f32 / self.lifetime as f32 {
                    spawned.push(Particle::smoke(self.pos, self.vel, &sprites.generic, 1.0));
                }
                // `yd -= 0.03 * gravity`.
                self.vel.y -= 0.03 * self.gravity;
                self.move_sized(chunks, table, 0.1);
                self.vel *= self.friction;
                if self.on_ground {
                    self.vel.x *= 0.7;
                    self.vel.z *= 0.7;
                }
                true
            }
        }
    }
}

/// The fluid at a point's block and the world height of its top.
pub(super) fn fluid_at(
    chunks: &ChunkStore,
    table: BlockStateTable,
    pos: DVec3,
) -> (FluidKind, f64) {
    let (x, y, z) = (
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    );
    let fluid = table
        .block_state_data(chunks.get_block_state(x, y, z))
        .fluid();
    if fluid.kind == FluidKind::Empty {
        return (FluidKind::Empty, 0.0);
    }
    let covered = chunks.get_block_state(x, y + 1, z);
    let height = if table.block_state_data(covered).fluid().kind == fluid.kind {
        1.0
    } else {
        f64::from(fluid.height())
    };
    (fluid.kind, f64::from(y) + height)
}

/// The box a particle of half-width `half` collides with.
pub fn small_box(pos: DVec3, half: f64) -> Aabb {
    Aabb::from_center(pos, half, half)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_wide_entry_throws_thirteen_of_each() {
        // 1 + 0.6 * 20 = 13: indexes 0..=12.
        let particles = water_entry_particles(0.0, 0.0, 64.0, 0.6, dvec3(0.0, -0.5, 0.0));
        assert_eq!(particles.iter().filter(|p| p.0).count(), 13);
        assert_eq!(particles.iter().filter(|p| !p.0).count(), 13);
        assert!(particles.iter().all(|p| p.1.y == 64.0));
        assert!(particles.iter().all(|p| p.1.x.abs() <= 0.6));
    }

    #[test]
    fn a_splash_hops_up_and_a_sideways_one_keeps_its_push() {
        let frames = [AtlasRegion::UNIT; 4];
        let plain = Particle::splash(DVec3::ZERO, DVec3::ZERO, &frames);
        assert!(plain.vel.y >= 0.1 && plain.vel.y < 0.3);
        let pushed = Particle::splash(DVec3::ZERO, dvec3(0.2, 0.0, -0.1), &frames);
        assert_eq!(pushed.vel, dvec3(0.2, 0.1, -0.1));
    }
}
