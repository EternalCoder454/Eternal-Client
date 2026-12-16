//! Eternal: a held filled map in first person, vanilla
//! `FirstPersonHandsAndItemsRenderer`'s `submitTwoHandedMap` (the main hand
//! holds it and the offhand is empty) and `submitOneHandedMap` (otherwise):
//! where the arms go, and the map's background and picture.

use std::f32::consts::PI;

use eternal_terrain::chunk::block_lighter::LightLevels;
use glam::{Mat4, Vec3};

use super::hand::{arm_invert, arm_part, player_arm_model};
use super::map::{MapPipeline, MapQuad, MapTexture, MapVertex};

/// An arm to draw for a held map: its model matrix, the arm's part pose
/// included.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapArm {
    pub model: Mat4,
    pub right_arm: bool,
}

/// What a held map draws in the hand pass.
#[derive(Default)]
pub struct HeldMapScene {
    pub arms: Vec<MapArm>,
    pub quads: Vec<MapQuad>,
}

/// One hand's map.
pub struct HeldMap {
    pub id: i32,
    pub main_hand: bool,
    /// Whether it's in the right arm.
    pub right_arm: bool,
    /// The hand's swing, 0 when it isn't swinging.
    pub swing: f32,
    pub inverse_arm_height: f32,
}

fn deg(degrees: f32) -> f32 {
    degrees.to_radians()
}

/// `calculateMapTilt`: 0 looking down, 1 looking ahead, for the player's
/// pitch in degrees.
fn map_tilt(x_rot: f32) -> f32 {
    let tilt = (1.0 - x_rot / 45.0 + 0.1).clamp(0.0, 1.0);
    -(tilt * PI).cos() * 0.5 + 0.5
}

/// `submitMapHand`: an arm holding the two-handed map from below.
fn map_hand(pose: Mat4, right_arm: bool) -> MapArm {
    let invert = arm_invert(right_arm);
    MapArm {
        model: pose
            * Mat4::from_rotation_y(deg(92.0))
            * Mat4::from_rotation_x(deg(45.0))
            * Mat4::from_rotation_z(deg(invert * -41.0))
            * Mat4::from_translation(Vec3::new(invert * 0.3, -1.1, 0.45))
            * arm_part(invert),
        right_arm,
    }
}

/// `submitTwoHandedMap`, swung with `WHACK`, a map's swing.
pub fn two_handed(
    scene: &mut HeldMapScene,
    maps: &MapPipeline,
    map: &HeldMap,
    x_rot: f32,
    light: LightLevels,
) {
    let attack = map.swing;
    let sqrt = attack.sqrt();
    let mut pose = Mat4::from_translation(Vec3::new(
        0.0,
        -(-0.2 * (attack * PI).sin()) / 2.0,
        -0.4 * (sqrt * PI).sin(),
    ));
    // `applyTwoHandedMapTilt`.
    let tilt = map_tilt(x_rot);
    pose *= Mat4::from_translation(Vec3::new(
        0.0,
        0.04 + map.inverse_arm_height * -1.2 + tilt * -0.5,
        -0.72,
    )) * Mat4::from_rotation_x(deg(tilt * -85.0));
    let hands = pose * Mat4::from_rotation_y(deg(90.0));
    scene.arms.push(map_hand(hands, true));
    scene.arms.push(map_hand(hands, false));
    pose *=
        Mat4::from_rotation_x(deg((sqrt * PI).sin() * 20.0)) * Mat4::from_scale(Vec3::splat(2.0));
    submit_map(scene, maps, pose, map.id, light);
}

/// `submitOneHandedMap`, swung with `WHACK`.
pub fn one_handed(scene: &mut HeldMapScene, maps: &MapPipeline, map: &HeldMap, light: LightLevels) {
    let invert = arm_invert(map.right_arm);
    let pose = Mat4::from_translation(Vec3::new(invert * 0.125, -0.125, 0.0));
    scene.arms.push(MapArm {
        model: pose
            * Mat4::from_rotation_z(deg(invert * 10.0))
            * player_arm_model(map.swing, map.inverse_arm_height, map.right_arm),
        right_arm: map.right_arm,
    });
    let mut pose = pose
        * Mat4::from_translation(Vec3::new(
            invert * 0.51,
            -0.08 + map.inverse_arm_height * -1.2,
            -0.75,
        ));
    if map.swing > 0.0 {
        let attack = map.swing;
        let sqrt = attack.sqrt();
        let swing = (sqrt * PI).sin();
        pose *= Mat4::from_translation(Vec3::new(
            invert * -0.5 * swing,
            0.4 * (sqrt * PI * 2.0).sin() - 0.3 * swing,
            -0.3 * (attack * PI).sin(),
        )) * Mat4::from_rotation_x(deg(swing * -45.0))
            * Mat4::from_rotation_y(deg(invert * swing * -30.0));
    }
    submit_map(scene, maps, pose, map.id, light);
}

/// `submitMap`: the background, checkered under a map with data, then the
/// map over it.
fn submit_map(
    scene: &mut HeldMapScene,
    maps: &MapPipeline,
    pose: Mat4,
    id: i32,
    light: LightLevels,
) {
    let pose = pose
        * Mat4::from_rotation_y(deg(180.0))
        * Mat4::from_rotation_z(deg(180.0))
        * Mat4::from_scale(Vec3::splat(0.38))
        * Mat4::from_translation(Vec3::new(-0.5, -0.5, 0.0))
        * Mat4::from_scale(Vec3::splat(1.0 / 128.0));
    let has_data = maps.has_picture(id);
    let lane = light.lane();
    let vertex = |x: f32, y: f32, u: f32, v: f32| MapVertex {
        position: pose.transform_point3(Vec3::new(x, y, 0.0)).into(),
        uv: [u, v],
        light: lane,
    };
    scene.quads.push(MapQuad {
        texture: if has_data {
            MapTexture::Checkerboard
        } else {
            MapTexture::Background
        },
        corners: [
            vertex(-7.0, 135.0, 0.0, 1.0),
            vertex(135.0, 135.0, 1.0, 1.0),
            vertex(135.0, -7.0, 1.0, 0.0),
            vertex(-7.0, -7.0, 0.0, 0.0),
        ],
    });
    if has_data {
        maps.push_map(&mut scene.quads, pose, id, false, light);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_tilts_from_flat_looking_down_to_upright_looking_ahead() {
        assert!((map_tilt(90.0) - 0.0).abs() < 1e-6);
        assert!((map_tilt(0.0) - 1.0).abs() < 1e-6);
        assert!(map_tilt(30.0) > 0.0 && map_tilt(30.0) < 1.0);
    }
}
