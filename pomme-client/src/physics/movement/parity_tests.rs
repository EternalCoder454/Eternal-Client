//! Tick-by-tick checks of `movement::tick` against trajectories worked out
//! from vanilla's `LivingEntity.travelInLava` / `travelInWater` / `travelInAir`
//! and `Entity.move` (26.4), in the same float and double operations.

use glam::dvec3;
use winit::keyboard::KeyCode;

use super::*;
use crate::mob_effect::{MOB_EFFECTS, MobEffectInstance};
use crate::world::block_entity_anim::BlockEntityAnimStore;
use crate::world::border::{WorldBorder, WorldBorderInit};

fn run(
    player: &mut LocalPlayer,
    input: &InputState,
    chunks: &ChunkStore,
    extra: &[Aabb],
    ticks: usize,
) {
    let anim = BlockEntityAnimStore::default();
    for _ in 0..ticks {
        tick(
            player,
            input,
            CollisionWorld::with_block_entities(chunks, BlockStateTable::native(), &anim)
                .with_extra_boxes(extra),
            &BlockTags::default(),
            1.0,
            false,
            None,
        );
    }
}

fn fill(chunks: &ChunkStore, name: &str, props: &[(&str, &str)], y: i32, radius: i32) {
    let table = BlockStateTable::native();
    let state = table.find_state(name, props);
    for x in 8 - radius..=8 + radius {
        for z in 8 - radius..=8 + radius {
            chunks.set_block_state(x, y, z, state, table);
        }
    }
}

fn effect(player: &mut LocalPlayer, name: &str) {
    let effect_id = MOB_EFFECTS.iter().position(|e| e.name == name).unwrap() as u32;
    player.effects.update(MobEffectInstance {
        effect_id,
        amplifier: 0,
        duration: 600,
        ambient: false,
        show_icon: false,
    });
}

fn lava_pool() -> ChunkStore {
    let chunks = ChunkStore::with_origin_chunk();
    fill(&chunks, "stone", &[], 63, 4);
    for y in 64..=66 {
        fill(&chunks, "lava", &[("level", "0")], y, 4);
    }
    chunks
}

/// `travelInLava` in deep lava: `v * 0.5` (the float drag), then
/// `-gravity / 4`, from rest.
#[test]
fn deep_lava_sinks_like_travel_in_lava() {
    let chunks = lava_pool();
    let mut player = LocalPlayer::new();
    player.position = dvec3(8.5, 66.0, 8.5).into();
    let expected = [
        (66.0, -0.02),
        (65.98, -0.03),
        (65.95, -0.035),
        (65.915, -0.037_500_000_000_000_006),
        (65.877_500_000_000_01, -0.038_750_000_000_000_01),
    ];
    for (y, vy) in expected {
        run(&mut player, &InputState::released(), &chunks, &[], 1);
        assert_eq!(player.position.y, y);
        assert_eq!(player.velocity.y, vy);
        assert!(player.lava_height > FLUID_JUMP_THRESHOLD);
        assert!(!player.in_water);
    }
}

/// Holding jump in deep lava adds `jumpInLiquid`'s 0.04f every tick.
#[test]
fn jumping_in_lava_rises_by_the_liquid_jump() {
    let chunks = lava_pool();
    let mut player = LocalPlayer::new();
    player.position = dvec3(8.5, 66.0, 8.5).into();
    let mut input = InputState::released();
    input.set_key_pressed_for_test(KeyCode::Space, true);
    let expected = [
        66.039_999_999_105_93,
        66.079_999_998_211_86,
        66.119_999_997_317_79,
        66.159_999_996_423_72,
    ];
    for y in expected {
        run(&mut player, &input, &chunks, &[], 1);
        assert_eq!(player.position.y, y);
        assert_eq!(player.velocity.y, -4.470_348_362_317_633e-10);
    }
}

/// Lava shallower than the jump threshold: `0.8` vertical drag, the water
/// falling adjustment, and `-gravity / 4`; standing on the floor the move
/// zeroes the velocity each tick.
#[test]
fn shallow_lava_on_the_floor_settles_at_minus_0_025() {
    let chunks = ChunkStore::with_origin_chunk();
    fill(&chunks, "stone", &[], 63, 4);
    fill(&chunks, "lava", &[("level", "5")], 64, 4);
    let mut player = LocalPlayer::new();
    player.position = dvec3(8.5, 64.0, 8.5).into();
    player.on_ground = true;
    for tick in 0..4 {
        run(&mut player, &InputState::released(), &chunks, &[], 1);
        assert!(player.lava_height > 0.0 && player.lava_height < FLUID_JUMP_THRESHOLD);
        assert_eq!(player.position.y, 64.0);
        // The first tick starts at rest, so nothing presses on the floor yet.
        assert_eq!(player.on_ground, tick > 0);
        assert_eq!(player.velocity.y, -0.005 - 0.08 / 4.0);
    }
}

/// `travelInWater` with Dolphin's Grace: the horizontal drag is 0.96f.
#[test]
fn dolphins_grace_sets_the_water_drag_to_0_96() {
    let chunks = ChunkStore::with_origin_chunk();
    fill(&chunks, "stone", &[], 60, 4);
    for y in 61..=68 {
        fill(&chunks, "water", &[("level", "0")], y, 4);
    }
    let mut player = LocalPlayer::new();
    player.position = dvec3(8.5, 65.0, 8.5).into();
    player.velocity = Velocity::new(0.1, 0.0, 0.0);
    effect(&mut player, "dolphins_grace");
    for (x, vx) in [
        (8.6, 0.095_999_997_854_232_8),
        (8.695_999_997_854_232, 0.092_159_995_880_127_01),
        (8.788_159_993_734_359, 0.088_473_594_067_382_95),
    ] {
        run(&mut player, &InputState::released(), &chunks, &[], 1);
        assert_eq!(player.position.x, x);
        assert_eq!(player.velocity.x, vx);
    }
    // Without it, the plain 0.8.
    let mut plain = LocalPlayer::new();
    plain.position = dvec3(8.5, 65.0, 8.5).into();
    plain.velocity = Velocity::new(0.1, 0.0, 0.0);
    run(&mut plain, &InputState::released(), &chunks, &[], 1);
    assert_eq!(plain.velocity.x, 0.1 * f64::from(0.8_f32));
}

/// Leather boots hold the player on top of powder snow; barefoot it sinks,
/// and is then stuck in it.
#[test]
fn leather_boots_walk_on_powder_snow() {
    use pomme_registry::builtin::ItemKind;
    let chunks = ChunkStore::with_origin_chunk();
    fill(&chunks, "stone", &[], 60, 4);
    fill(&chunks, "powder_snow", &[], 61, 4);
    fill(&chunks, "powder_snow", &[], 62, 4);
    fill(&chunks, "powder_snow", &[], 63, 4);

    let mut boots = LocalPlayer::new();
    boots.position = dvec3(8.5, 64.0, 8.5).into();
    boots.on_ground = true;
    boots.inventory.set_slot(
        crate::player::inventory::ARMOR_END - 1,
        pomme_item::ItemStack::new(ItemKind::LeatherBoots, 1),
    );
    run(&mut boots, &InputState::released(), &chunks, &[], 10);
    assert_eq!(boots.position.y, 64.0);
    assert!(boots.on_ground);
    assert_eq!(boots.stuck_speed, DVec3::ZERO);

    let mut barefoot = LocalPlayer::new();
    barefoot.position = dvec3(8.5, 64.0, 8.5).into();
    barefoot.on_ground = true;
    run(&mut barefoot, &InputState::released(), &chunks, &[], 3);
    assert!(barefoot.position.y < 64.0);
    assert!(barefoot.in_powder_snow);
    assert_eq!(
        barefoot.stuck_speed,
        dvec3(f64::from(0.9_f32), 1.5, f64::from(0.9_f32))
    );
}

/// A cobweb scales the next move once (`stuckSpeedMultiplier`).
#[test]
fn a_cobweb_scales_the_next_move() {
    let chunks = ChunkStore::with_origin_chunk();
    let table = BlockStateTable::native();
    chunks.set_block_state(8, 64, 8, table.find_state("cobweb", &[]), table);
    let mut player = LocalPlayer::new();
    player.position = dvec3(8.5, 64.0, 8.5).into();
    run(&mut player, &InputState::released(), &chunks, &[], 1);
    assert_eq!(player.position.y, 64.0);
    assert_eq!(player.velocity.y, -0.078_400_001_525_878_9);
    assert_eq!(player.stuck_speed, dvec3(0.25, f64::from(0.05_f32), 0.25));
    run(&mut player, &InputState::released(), &chunks, &[], 1);
    assert_eq!(player.position.y, 63.996_079_999_865_294);
    assert_eq!(player.velocity.y, -0.078_400_001_525_878_9);
}

/// Spectators pass through blocks (`Entity.move` with `noPhysics`).
#[test]
fn a_spectator_moves_through_stone() {
    let chunks = ChunkStore::with_origin_chunk();
    let table = BlockStateTable::native();
    let stone = table.find_state("stone", &[]);
    for x in 7..=12 {
        for y in 63..=66 {
            for z in 7..=9 {
                chunks.set_block_state(x, y, z, stone, table);
            }
        }
    }
    let mut player = LocalPlayer::new();
    player.game_mode = 3;
    player.may_fly = true;
    player.position = dvec3(8.5, 64.0, 8.5).into();
    player.velocity = Velocity::new(0.5, 0.0, 0.0);
    run(&mut player, &InputState::released(), &chunks, &[], 1);
    assert_eq!(player.position.x, 9.0);
    assert!(!player.horizontal_collision);
    assert!(!player.on_ground);
}

/// Over a chunk the client hasn't got, vertical speed is a flat -0.1 (before
/// the 0.98f drag), and 0 at the bottom of the world.
#[test]
fn an_unloaded_chunk_holds_the_fall_at_minus_0_1() {
    let chunks = ChunkStore::new(2);
    let mut player = LocalPlayer::new();
    player.position = dvec3(8.5, 64.0, 8.5).into();
    run(&mut player, &InputState::released(), &chunks, &[], 1);
    assert_eq!(player.velocity.y, -0.098_000_001_907_348_64);

    let mut deep = LocalPlayer::new();
    deep.position = dvec3(8.5, f64::from(chunks.min_y()) - 5.0, 8.5).into();
    run(&mut deep, &InputState::released(), &chunks, &[], 1);
    assert_eq!(deep.velocity.y, 0.0);
}

/// The world border's wall stops the player at its whole-block edge.
#[test]
fn the_world_border_stops_the_player() {
    let chunks = ChunkStore::with_origin_chunk();
    fill(&chunks, "stone", &[], 63, 4);
    let mut border = WorldBorder::default();
    border.initialize(WorldBorderInit {
        center_x: 8.0,
        center_z: 8.0,
        old_size: 10.0,
        new_size: 10.0,
        lerp_ticks: 0,
        absolute_max_size: 29_999_984,
        warning_blocks: 5,
        warning_time: 15,
    });
    let mut player = LocalPlayer::new();
    player.position = dvec3(12.5, 64.0, 8.5).into();
    player.on_ground = true;
    player.velocity = Velocity::new(0.5, 0.0, 0.0);
    let boxes = border
        .collision_boxes(*player.position, &player.bounding_box())
        .unwrap();
    run(&mut player, &InputState::released(), &chunks, &boxes, 1);
    assert_eq!(player.position.x, 12.699_999_988_079_071);
    assert!(player.horizontal_collision);
}

/// `travelInAir`'s levitation branch: `y + (0.05 * (amp + 1) - y) * 0.2`
/// instead of gravity, then the 0.98f drag; it also forgives the fall.
#[test]
fn levitation_replaces_gravity() {
    let chunks = ChunkStore::with_origin_chunk();
    let mut player = LocalPlayer::new();
    player.position = dvec3(8.5, 70.0, 8.5).into();
    player.fall_distance = 7.0;
    effect(&mut player, "levitation");
    for (y, vy) in [
        (70.0, 0.009_800_000_190_734_865),
        (70.009_800_000_190_74, 0.017_483_200_489_807_137),
        (70.027_283_200_680_54, 0.023_506_829_641_516_13),
    ] {
        run(&mut player, &InputState::released(), &chunks, &[], 1);
        assert_eq!(player.position.y, y);
        assert_eq!(player.velocity.y, vy);
        assert_eq!(player.fall_distance, 0.0);
    }
}

/// Slow falling caps gravity at 0.01 while falling (not while rising).
#[test]
fn slow_falling_caps_gravity_while_falling() {
    let chunks = ChunkStore::with_origin_chunk();
    let mut slow = LocalPlayer::new();
    slow.position = dvec3(8.5, 100.0, 8.5).into();
    slow.velocity = Velocity::new(0.0, -0.1, 0.0);
    slow.fall_distance = 9.0;
    effect(&mut slow, "slow_falling");
    run(&mut slow, &InputState::released(), &chunks, &[], 1);
    assert_eq!(slow.position.y, 99.9);
    assert_eq!(slow.velocity.y, -0.107_800_002_098_083_49);
    // Reset before the move, which then adds its own 0.1 (as a float).
    assert_eq!(slow.fall_distance, f64::from(0.1_f32));

    let mut rising = LocalPlayer::new();
    rising.position = dvec3(8.5, 100.0, 8.5).into();
    rising.velocity = Velocity::new(0.0, 0.1, 0.0);
    effect(&mut rising, "slow_falling");
    run(&mut rising, &InputState::released(), &chunks, &[], 1);
    assert_eq!(rising.velocity.y, (0.1 - 0.08) * f64::from(0.98_f32));
}

/// Lava halves the fall distance (`Fluid.fallDistanceMultiplier` 0.5).
#[test]
fn lava_halves_the_fall_distance() {
    let chunks = lava_pool();
    let mut player = LocalPlayer::new();
    player.position = dvec3(8.5, 66.0, 8.5).into();
    player.fall_distance = 10.0;
    run(&mut player, &InputState::released(), &chunks, &[], 1);
    assert_eq!(player.fall_distance, 5.0);
}

/// A move that crosses a cobweb and ends past it still sticks the player.
#[test]
fn inside_block_effects_follow_the_path_of_the_move() {
    let chunks = ChunkStore::with_origin_chunk();
    let table = BlockStateTable::native();
    chunks.set_block_state(8, 64, 8, table.find_state("cobweb", &[]), table);
    let mut player = LocalPlayer::new();
    player.position = dvec3(7.5, 64.0, 8.5).into();
    player.velocity = Velocity::new(2.0, 0.0, 0.0);
    run(&mut player, &InputState::released(), &chunks, &[], 1);
    assert_eq!(player.position.x, 9.5);
    assert_eq!(player.stuck_speed, dvec3(0.25, f64::from(0.05_f32), 0.25));
}

/// A falling player meets powder snow's 0.9 high shape: feet above it are
/// outside the block; standing still they are inside it.
#[test]
fn a_falling_player_is_inside_powder_snow_only_below_its_0_9_shape() {
    let table = BlockStateTable::native();
    let chunks = ChunkStore::with_origin_chunk();
    chunks.set_block_state(8, 63, 8, table.find_state("powder_snow", &[]), table);
    let mut falling = LocalPlayer::new();
    falling.position = dvec3(8.5, 63.95, 8.5).into();
    falling.fall_distance = 3.0;
    falling.stuck_speed = DVec3::ZERO;
    run(&mut falling, &InputState::released(), &chunks, &[], 1);
    // `makeStuckInBlock` also resets the fall, so a fall left means no hit.
    assert!(!falling.in_powder_snow);
    assert_eq!(falling.stuck_speed, DVec3::ZERO);

    let mut slow = LocalPlayer::new();
    slow.position = dvec3(8.5, 63.95, 8.5).into();
    run(&mut slow, &InputState::released(), &chunks, &[], 1);
    assert!(slow.in_powder_snow);
}
