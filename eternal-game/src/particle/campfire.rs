//! Eternal: a campfire's smoke (vanilla `CampfireSmokeParticle`) and what
//! makes it (`CampfireBlockEntity.particleTick`, `CampfireBlock.
//! makeParticles`). Our own port of the documented behaviour.

use eternal_world::block::direction::Direction;
use eternal_world::position::BlockPos;
use glam::{DVec3, dvec3};

use super::{Kind, Particle, ServerParticleKind};
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::block::BlockStateTable;
use crate::world::chunk::ChunkStore;

/// `assets/minecraft/particles/campfire_cosy_smoke.json` (and
/// `campfire_signal_smoke.json`): one picked at random.
pub const BIG_SMOKE_SPRITES: [&str; 12] = [
    "particle/big_smoke_0",
    "particle/big_smoke_1",
    "particle/big_smoke_2",
    "particle/big_smoke_3",
    "particle/big_smoke_4",
    "particle/big_smoke_5",
    "particle/big_smoke_6",
    "particle/big_smoke_7",
    "particle/big_smoke_8",
    "particle/big_smoke_9",
    "particle/big_smoke_10",
    "particle/big_smoke_11",
];

impl Particle {
    /// `CampfireSmokeParticle` as its two providers make it: three times the
    /// usual size, a quarter-block box, nearly weightless, rising on the
    /// spawn speed; a signal fire's lives far longer. Alpha 0.95 for the
    /// signal, 0.9 for the cosy one.
    pub fn campfire_smoke(
        pos: DVec3,
        velocity: DVec3,
        signal: bool,
        frames: &[AtlasRegion; 12],
    ) -> Self {
        let mut p = Self::base(Kind::CampfireSmoke, pos, DVec3::ZERO);
        p.size *= 3.0;
        p.lifetime = fastrand::i32(0..50) + if signal { 280 } else { 80 };
        p.gravity = 3.0e-6;
        p.vel = dvec3(
            velocity.x,
            velocity.y + f64::from(fastrand::f32() / 500.0),
            velocity.z,
        );
        p.alpha = if signal { 0.95 } else { 0.9 };
        p.set_sprite(&frames[fastrand::usize(0..frames.len())]);
        p
    }

    /// `CampfireSmokeParticle.tick`: a random sideways drift, falling by its
    /// gravity and fading out over its last 60 ticks; gone once it is clear.
    pub(crate) fn tick_campfire_smoke(
        &mut self,
        chunks: &ChunkStore,
        table: BlockStateTable,
    ) -> bool {
        self.prev_pos = self.pos;
        let age = self.age;
        self.age += 1;
        if age >= self.lifetime || self.alpha <= 0.0 {
            return false;
        }
        let drift = || {
            let step = f64::from(fastrand::f32() / 5000.0);
            if fastrand::bool() { step } else { -step }
        };
        self.vel.x += drift();
        self.vel.z += drift();
        self.vel.y -= self.gravity;
        self.move_sized(chunks, table, 0.125);
        if self.age >= self.lifetime - 60 && self.alpha > 0.01 {
            self.alpha -= 0.015;
        }
        true
    }
}

/// `CampfireBlockEntity.particleTick` for a lit campfire at `pos` facing
/// `facing` (`FACING.get2DDataValue`) with items in `slots`: now and then a
/// few puffs of its smoke, and smoke over each slot that cooks.
pub fn campfire_particles(
    pos: BlockPos,
    signal: bool,
    facing: Direction,
    slots: [bool; 4],
) -> Vec<(ServerParticleKind, DVec3, DVec3)> {
    let mut out = Vec::new();
    if fastrand::f32() < 0.11 {
        for _ in 0..fastrand::i32(0..2) + 2 {
            out.push(make_smoke(pos, signal));
        }
    }
    let rotation = horizontal_index(facing);
    for (slot, cooking) in slots.into_iter().enumerate() {
        if !cooking || fastrand::f32() >= 0.2 {
            continue;
        }
        let side = horizontal_from_index((slot as i32 + rotation).rem_euclid(4));
        let clockwise = horizontal_from_index((horizontal_index(side) + 1).rem_euclid(4));
        let [sx, _, sz] = side.offset();
        let [cx, _, cz] = clockwise.offset();
        let reach = f64::from(0.3125f32);
        let at = dvec3(
            f64::from(pos.x) + 0.5 - f64::from(sx) * reach + f64::from(cx) * reach,
            f64::from(pos.y) + 0.5,
            f64::from(pos.z) + 0.5 - f64::from(sz) * reach + f64::from(cz) * reach,
        );
        for _ in 0..4 {
            out.push((ServerParticleKind::Smoke, at, dvec3(0.0, 5.0e-4, 0.0)));
        }
    }
    out
}

/// `CampfireBlock.makeParticles` without the extra smoke: one puff from
/// somewhere over the fire, rising at 0.07.
fn make_smoke(pos: BlockPos, signal: bool) -> (ServerParticleKind, DVec3, DVec3) {
    let kind = if signal {
        ServerParticleKind::CampfireSignalSmoke
    } else {
        ServerParticleKind::CampfireCosySmoke
    };
    let spread = || {
        let offset = fastrand::f64() / 3.0;
        if fastrand::bool() { offset } else { -offset }
    };
    let at = dvec3(
        f64::from(pos.x) + 0.5 + spread(),
        f64::from(pos.y) + fastrand::f64() + fastrand::f64(),
        f64::from(pos.z) + 0.5 + spread(),
    );
    (kind, at, dvec3(0.0, 0.07, 0.0))
}

/// `Direction.get2DDataValue`: south, west, north, east.
fn horizontal_index(direction: Direction) -> i32 {
    match direction {
        Direction::South => 0,
        Direction::West => 1,
        Direction::North => 2,
        Direction::East => 3,
        Direction::Down | Direction::Up => 0,
    }
}

/// `Direction.from2DDataValue`.
fn horizontal_from_index(index: i32) -> Direction {
    match index {
        0 => Direction::South,
        1 => Direction::West,
        2 => Direction::North,
        _ => Direction::East,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The puffs start over the fire, within a third of a block of its
    /// middle and up to two blocks above its base, rising at 0.07.
    #[test]
    fn smoke_starts_over_the_fire() {
        for _ in 0..200 {
            let (kind, at, velocity) = make_smoke(BlockPos::new(10, 64, -3), true);
            assert_eq!(kind, ServerParticleKind::CampfireSignalSmoke);
            assert!((at.x - 10.5).abs() <= 1.0 / 3.0 && (at.z + 2.5).abs() <= 1.0 / 3.0);
            assert!((64.0..66.0).contains(&at.y));
            assert_eq!(velocity, dvec3(0.0, 0.07, 0.0));
        }
    }

    /// A cooking slot smokes over its corner, `pos + 0.5 - side +
    /// clockwise`: slot 0 of a campfire facing south at the north-west.
    #[test]
    fn cooking_smoke_sits_over_its_slot() {
        let mut seen = false;
        for _ in 0..200 {
            for (kind, at, _) in campfire_particles(
                BlockPos::new(0, 0, 0),
                false,
                Direction::South,
                [true, false, false, false],
            ) {
                if kind == ServerParticleKind::Smoke {
                    seen = true;
                    // Slot 0 facing south: side south (+z), clockwise west
                    // (-x).
                    let reach = f64::from(0.3125f32);
                    assert_eq!(at, dvec3(0.5 - reach, 0.5, 0.5 - reach));
                }
            }
        }
        assert!(seen);
    }
}
