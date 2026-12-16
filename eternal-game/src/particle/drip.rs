//! Eternal: dripping water and lava (vanilla `DripParticle`: a drop that
//! hangs, falls, then splashes or lands) and the specks in still water
//! (`SuspendedParticle` from `UnderwaterProvider`). Our own port of the
//! documented behaviour; drops have their own tick.

use glam::{DVec3, dvec3};

use super::{Kind, Particle, ParticleSprites};
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::block::{BlockStateTable, FluidKind};
use crate::world::chunk::ChunkStore;

/// `assets/minecraft/particles/dripping_water.json` and the other hanging
/// drops.
pub const DRIP_HANG_SPRITE: &str = "particle/drip_hang";
/// `falling_water.json` and the other falling drops.
pub const DRIP_FALL_SPRITE: &str = "particle/drip_fall";
/// `landing_lava.json`.
pub const DRIP_LAND_SPRITE: &str = "particle/drip_land";

/// Where in its life a drop is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Drip {
    /// `DripHangParticle` (`CoolingDripHangParticle` for lava).
    Hang(FluidKind),
    /// `FallAndLandParticle`.
    Fall(FluidKind),
    /// `DripLandParticle`.
    Land,
}

/// `ParticleProviders`' water drop colour.
const WATER_DROP: [f32; 3] = [0.2, 0.3, 1.0];
/// The falling and landed lava drop's colour.
const LAVA_DROP: [f32; 3] = [1.0, 0.285_714_3, 0.083_333_336];
/// `DripParticle`'s 0.01-wide box.
const DROP_HALF_WIDTH: f64 = 0.005;

/// `CoolingDripHangParticle.preMoveUpdate`'s colour: yellow-white
/// cooling to red as it hangs.
fn cooling(lifetime: i32) -> [f32; 3] {
    let hung = (40 - lifetime) as f32;
    [1.0, 16.0 / (hung + 16.0), 4.0 / (hung + 8.0)]
}

fn drop_color(fluid: FluidKind) -> [f32; 3] {
    match fluid {
        FluidKind::Lava => LAVA_DROP,
        _ => WATER_DROP,
    }
}

impl Particle {
    /// `DripParticle`'s constructor: no motion, gravity 0.06.
    fn drop(drip: Drip, pos: DVec3, sprite: &AtlasRegion) -> Self {
        let mut p = Self::base(Kind::Drip(drip), pos, DVec3::ZERO);
        p.gravity = f64::from(0.06_f32);
        p.set_sprite(sprite);
        p
    }

    /// `DRIPPING_WATER` / `DRIPPING_LAVA`: hangs 40 ticks, barely moving.
    pub(super) fn dripping(fluid: FluidKind, pos: DVec3, sprites: &ParticleSprites) -> Self {
        let mut p = Self::drop(Drip::Hang(fluid), pos, &sprites.drip_hang);
        p.gravity = f64::from(0.06_f32 * 0.02);
        p.lifetime = 40;
        p.color = match fluid {
            FluidKind::Lava => cooling(40),
            _ => WATER_DROP,
        };
        p
    }

    /// `FALLING_WATER` / `FALLING_LAVA`: `FallingParticle`'s lifetime.
    pub(super) fn falling(
        fluid: FluidKind,
        pos: DVec3,
        vel: DVec3,
        sprites: &ParticleSprites,
    ) -> Self {
        let mut p = Self::drop(Drip::Fall(fluid), pos, &sprites.drip_fall);
        p.vel = vel;
        p.lifetime = (64.0 / (fastrand::f64() * 0.8 + 0.2)) as i32;
        p.color = drop_color(fluid);
        p
    }

    /// `LANDING_LAVA`: lies where it fell for a moment.
    pub(super) fn landing_lava(pos: DVec3, sprites: &ParticleSprites) -> Self {
        let mut p = Self::drop(Drip::Land, pos, &sprites.drip_land);
        p.lifetime = (16.0 / (fastrand::f64() * 0.8 + 0.2)) as i32;
        p.color = LAVA_DROP;
        p
    }

    /// `UNDERWATER`: `SuspendedParticle`'s short constructor, a still,
    /// blue-grey speck an eighth below where it was spawned.
    pub(super) fn underwater(pos: DVec3, sprites: &ParticleSprites) -> Self {
        let mut p = Self::base(Kind::Suspended, pos - dvec3(0.0, 0.125, 0.0), DVec3::ZERO);
        p.set_sprite(&sprites.generic[fastrand::usize(0..sprites.generic.len())]);
        p.size *= fastrand::f32() * 0.6 + 0.2;
        p.lifetime = (16.0 / (fastrand::f64() * 0.8 + 0.2)) as i32;
        p.friction = 1.0;
        p.color = [0.4, 0.4, 0.7];
        p
    }

    /// `DripParticle.tick` with each kind's `preMoveUpdate` and
    /// `postMoveUpdate`; a drop that ends spawns the next into `spawned`.
    pub(super) fn tick_drip(
        &mut self,
        drip: Drip,
        chunks: &ChunkStore,
        table: BlockStateTable,
        sprites: &ParticleSprites,
        spawned: &mut Vec<Particle>,
    ) -> bool {
        self.prev_pos = self.pos;
        if let Drip::Hang(FluidKind::Lava) = drip {
            self.color = cooling(self.lifetime);
        }
        let expired = self.lifetime <= 0;
        self.lifetime -= 1;
        if expired {
            if let Drip::Hang(fluid) = drip {
                spawned.push(Particle::falling(fluid, self.pos, self.vel, sprites));
            }
            return false;
        }
        self.vel.y -= self.gravity;
        self.move_sized(chunks, table, DROP_HALF_WIDTH);
        match drip {
            Drip::Hang(_) => self.vel *= 0.02,
            Drip::Fall(fluid) if self.on_ground => {
                spawned.push(match fluid {
                    FluidKind::Lava => Particle::landing_lava(self.pos, sprites),
                    _ => Particle::splash(self.pos, DVec3::ZERO, &sprites.splash),
                });
                return false;
            }
            Drip::Fall(_) | Drip::Land => {}
        }
        self.vel *= 0.98;
        // Gone once inside the fluid it came from.
        let own = match drip {
            Drip::Hang(fluid) | Drip::Fall(fluid) => fluid,
            Drip::Land => FluidKind::Lava,
        };
        let (fluid, top) = super::water::fluid_at(chunks, table, self.pos);
        !(fluid == own && self.pos.y < top)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lava_drop_cools_from_yellow_to_red() {
        assert_eq!(cooling(40), [1.0, 1.0, 0.5]);
        let [_, g, b] = cooling(0);
        assert!(g < 0.3 && b < 0.1);
    }
}
