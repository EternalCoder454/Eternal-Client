//! Eternal: the blocks whose `animateTick` makes sounds and particles:
//! fire and soul fire (`BaseFireBlock`), torches, lava and flowing water
//! (their fluids' `animateTick`) and a lit campfire's crackle. Our own port
//! of the documented behaviour; each draw order follows vanilla's.
//!
//! A campfire's smoke is its block entity's (`block_entity_client::
//! campfire_particles`).
//!
//! TODO: the dripping water and lava particles, and the underwater
//! particles.

use eternal_world::block::BlockStateData;
use eternal_world::block::direction::Direction;
use eternal_world::position::BlockPos;
use glam::{DVec3, dvec3};

use super::{Block, BlockData};
use crate::particle::ServerParticleKind;
use crate::world::level::LevelContext;

#[derive(Clone, Copy)]
enum Animated {
    Fire,
    SoulFire,
    Torch { soul: bool },
    WallTorch { soul: bool },
    Lava,
    Water,
    Campfire,
}

struct AnimatedBlock {
    block_data: BlockData,
    kind: Animated,
}

/// The animated block named `name`, if it is one.
pub fn create(name: &str, block_data: BlockData) -> Option<Box<dyn Block>> {
    let kind = match name {
        "fire" => Animated::Fire,
        "soul_fire" => Animated::SoulFire,
        "torch" => Animated::Torch { soul: false },
        "soul_torch" => Animated::Torch { soul: true },
        "wall_torch" => Animated::WallTorch { soul: false },
        "soul_wall_torch" => Animated::WallTorch { soul: true },
        "lava" => Animated::Lava,
        "water" => Animated::Water,
        "campfire" | "soul_campfire" => Animated::Campfire,
        _ => return None,
    };
    Some(Box::new(AnimatedBlock { block_data, kind }))
}

impl Block for AnimatedBlock {
    fn block_data(&self) -> &BlockData {
        &self.block_data
    }

    fn animate_tick(
        &self,
        _state: pomme_block::BlockState,
        pos: BlockPos,
        level: &mut LevelContext<'_>,
        random: &mut fastrand::Rng,
    ) {
        let data = level.block_data(pos);
        match self.kind {
            Animated::Fire => fire(pos, level, random, is_flammable),
            Animated::SoulFire => fire(pos, level, random, is_soul_fire_base),
            Animated::Torch { soul } => torch(pos, level, soul, DVec3::ZERO),
            Animated::WallTorch { soul } => {
                let opposite = match data.properties().get("facing") {
                    Some("north") => Direction::South,
                    Some("south") => Direction::North,
                    Some("west") => Direction::East,
                    _ => Direction::West,
                };
                let [x, _, z] = opposite.offset();
                torch(
                    pos,
                    level,
                    soul,
                    dvec3(0.27 * x as f64, 0.22, 0.27 * z as f64),
                );
            }
            Animated::Lava => lava(pos, level, random),
            Animated::Water => water(pos, data, level, random),
            Animated::Campfire => campfire(pos, data, level, random),
        }
    }
}

/// `BaseFireBlock.animateTick`.
fn fire(
    pos: BlockPos,
    level: &mut LevelContext<'_>,
    random: &mut fastrand::Rng,
    can_burn: fn(&str) -> bool,
) {
    if random.i32(0..24) == 0 {
        level.play_sound(
            "block.fire.ambient",
            pos.center(),
            1.0 + random.f32(),
            random.f32() * 0.7 + 0.3,
        );
    }
    let corner = pos.corner();
    let below = level.block_data(pos.relative(Direction::Down));
    if !can_burn(below.id()) && !is_sturdy_top(below) {
        let burns = |level: &LevelContext<'_>, direction| {
            can_burn(level.block_data(pos.relative(direction)).id())
        };
        let smoke = |level: &mut LevelContext<'_>, at: DVec3| {
            level.add_particle(ServerParticleKind::LargeSmoke, at, DVec3::ZERO);
        };
        if burns(level, Direction::West) {
            for _ in 0..2 {
                let at = dvec3(
                    corner.x + random.f64() * 0.1,
                    corner.y + random.f64(),
                    corner.z + random.f64(),
                );
                smoke(level, at);
            }
        }
        if burns(level, Direction::East) {
            for _ in 0..2 {
                let at = dvec3(
                    corner.x + 1.0 - random.f64() * 0.1,
                    corner.y + random.f64(),
                    corner.z + random.f64(),
                );
                smoke(level, at);
            }
        }
        if burns(level, Direction::North) {
            for _ in 0..2 {
                let at = dvec3(
                    corner.x + random.f64(),
                    corner.y + random.f64(),
                    corner.z + random.f64() * 0.1,
                );
                smoke(level, at);
            }
        }
        if burns(level, Direction::South) {
            for _ in 0..2 {
                let at = dvec3(
                    corner.x + random.f64(),
                    corner.y + random.f64(),
                    corner.z + 1.0 - random.f64() * 0.1,
                );
                smoke(level, at);
            }
        }
        if burns(level, Direction::Up) {
            for _ in 0..2 {
                let at = dvec3(
                    corner.x + random.f64(),
                    corner.y + 1.0 - random.f64() * 0.1,
                    corner.z + random.f64(),
                );
                smoke(level, at);
            }
        }
    } else {
        for _ in 0..3 {
            let at = dvec3(
                corner.x + random.f64(),
                corner.y + random.f64() * 0.5 + 0.5,
                corner.z + random.f64(),
            );
            level.add_particle(ServerParticleKind::LargeSmoke, at, DVec3::ZERO);
        }
    }
}

/// `TorchBlock.animateTick` (and `WallTorchBlock`'s, offset towards the
/// open side): smoke and the flame.
fn torch(pos: BlockPos, level: &mut LevelContext<'_>, soul: bool, offset: DVec3) {
    let at = dvec3(pos.x as f64 + 0.5, pos.y as f64 + 0.7, pos.z as f64 + 0.5) + offset;
    level.add_particle(ServerParticleKind::Smoke, at, DVec3::ZERO);
    let flame = if soul {
        ServerParticleKind::SoulFireFlame
    } else {
        ServerParticleKind::Flame
    };
    level.add_particle(flame, at, DVec3::ZERO);
}

/// `LavaFluid.animateTick`: a pop and the ambient bubbling, only under open
/// air.
fn lava(pos: BlockPos, level: &mut LevelContext<'_>, random: &mut fastrand::Rng) {
    let above = level.block_data(pos.relative(Direction::Up));
    if !(above.is_air() && !above.occludes_neighbor_faces()) {
        return;
    }
    if random.i32(0..100) == 0 {
        let at = dvec3(
            pos.x as f64 + random.f64(),
            pos.y as f64 + 1.0,
            pos.z as f64 + random.f64(),
        );
        level.add_particle(ServerParticleKind::Lava, at, DVec3::ZERO);
        level.play_sound(
            "block.lava.pop",
            at,
            0.2 + random.f32() * 0.2,
            0.9 + random.f32() * 0.15,
        );
    }
    if random.i32(0..200) == 0 {
        level.play_sound(
            "block.lava.ambient",
            pos.corner(),
            0.2 + random.f32() * 0.2,
            0.9 + random.f32() * 0.15,
        );
    }
}

/// `WaterFluid.animateTick`: flowing water, not falling, burbles.
fn water(
    pos: BlockPos,
    data: &BlockStateData,
    level: &mut LevelContext<'_>,
    random: &mut fastrand::Rng,
) {
    let fluid = data.fluid();
    if fluid.amount < 8 && !fluid.falling && random.i32(0..64) == 0 {
        level.play_sound(
            "block.water.ambient",
            pos.center(),
            random.f32() * 0.25 + 0.75,
            random.f32() + 0.5,
        );
    }
}

/// `CampfireBlock.animateTick`: the crackle, and an ember flying off now
/// and then.
fn campfire(
    pos: BlockPos,
    data: &BlockStateData,
    level: &mut LevelContext<'_>,
    random: &mut fastrand::Rng,
) {
    if data.properties().get("lit") != Some("true") {
        return;
    }
    if random.i32(0..10) == 0 {
        level.play_sound(
            "block.campfire.crackle",
            pos.center(),
            0.5 + random.f32(),
            random.f32() * 0.7 + 0.6,
        );
    }
    if random.i32(0..5) == 0 {
        let at = pos.center();
        for _ in 0..random.i32(0..1) + 1 {
            level.add_particle(ServerParticleKind::Lava, at, DVec3::ZERO);
        }
    }
}

/// `BlockState.isFaceSturdy(UP)`, as a full cube that occludes.
fn is_sturdy_top(data: &BlockStateData) -> bool {
    data.occludes_neighbor_faces()
}

/// `SoulFireBlock.canSurviveOnBlock`: `SOUL_FIRE_BASE_BLOCKS`.
fn is_soul_fire_base(id: &str) -> bool {
    matches!(id, "soul_sand" | "soul_soil")
}

/// `FireBlock.canBurn`: a block with an ignite odds above zero
/// (`FireBlock.bootStrap`'s flammable blocks).
fn is_flammable(id: &str) -> bool {
    const WOODS: [&str; 10] = [
        "oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "pale_oak", "mangrove", "cherry",
        "bamboo",
    ];
    if matches!(
        id,
        "tnt"
            | "bookshelf"
            | "chiseled_bookshelf"
            | "hay_block"
            | "coal_block"
            | "dried_kelp_block"
            | "bamboo"
            | "scaffolding"
            | "lectern"
            | "composter"
            | "beehive"
            | "bee_nest"
            | "sweet_berry_bush"
            | "vine"
            | "glow_lichen"
            | "short_grass"
            | "tall_grass"
            | "fern"
            | "large_fern"
            | "dead_bush"
            | "short_dry_grass"
            | "tall_dry_grass"
            | "bush"
            | "dandelion"
            | "poppy"
            | "blue_orchid"
            | "allium"
            | "azure_bluet"
            | "red_tulip"
            | "orange_tulip"
            | "white_tulip"
            | "pink_tulip"
            | "oxeye_daisy"
            | "cornflower"
            | "lily_of_the_valley"
            | "wither_rose"
            | "torchflower"
            | "sunflower"
            | "lilac"
            | "rose_bush"
            | "peony"
            | "pitcher_plant"
            | "moss_carpet"
            | "pale_moss_carpet"
            | "hanging_roots"
            | "spore_blossom"
            | "big_dripleaf"
            | "small_dripleaf"
    ) {
        return true;
    }
    if id.ends_with("_leaves") || id.ends_with("_wool") {
        return true;
    }
    if id.ends_with("_carpet") {
        return true;
    }
    let wood = id.strip_prefix("stripped_").unwrap_or(id);
    WOODS.iter().any(|w| {
        wood.strip_prefix(w)
            .and_then(|rest| rest.strip_prefix('_'))
            .is_some_and(|rest| {
                matches!(
                    rest,
                    "planks"
                        | "slab"
                        | "stairs"
                        | "fence"
                        | "fence_gate"
                        | "log"
                        | "wood"
                        | "block"
                        | "mosaic"
                        | "mosaic_slab"
                        | "mosaic_stairs"
                )
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flammable_blocks_are_the_burnable_ones() {
        for id in [
            "oak_planks",
            "stripped_birch_log",
            "dark_oak_fence_gate",
            "bamboo_mosaic_slab",
            "white_wool",
            "azalea_leaves",
            "tnt",
        ] {
            assert!(is_flammable(id), "{id}");
        }
        for id in [
            "netherrack",
            "stone",
            "crimson_planks",
            "warped_stairs",
            "snow",
            "fire",
            "oak_door",
        ] {
            assert!(!is_flammable(id), "{id}");
        }
    }

    #[test]
    fn soul_fire_stands_on_soul_blocks() {
        assert!(is_soul_fire_base("soul_sand"));
        assert!(is_soul_fire_base("soul_soil"));
        assert!(!is_soul_fire_base("netherrack"));
    }
}
