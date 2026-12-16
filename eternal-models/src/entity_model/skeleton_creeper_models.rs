//! Skeleton family, bogged and creeper models.

#[allow(unused_imports)]
use super::*;

/// Skeleton: humanoid layout with thin 2×12×2 limbs, 64×32 sheet
/// (`SkeletonModel.createDefaultSkeletonMesh`).
pub(super) fn skeleton_parts() -> Vec<EntityPart> {
    let arm = ModelCube {
        origin: Vec3::new(-1.0, -2.0, -1.0),
        size: Vec3::new(2.0, 12.0, 2.0),
        tex_offset: (40, 16),
        deformation: 0.0,
        mirror: false,
    };
    let leg = ModelCube {
        origin: Vec3::new(-1.0, 0.0, -1.0),
        size: Vec3::new(2.0, 12.0, 2.0),
        tex_offset: (0, 16),
        deformation: 0.0,
        mirror: false,
    };
    humanoid_parts(arm, leg, 2.0)
}

pub fn bake_skeleton_model() -> BakedEntityModel {
    bake_model(skeleton_parts(), 64, 32)
}

/// Vanilla `ModelLayers.WITHER_SKELETON`: the skeleton under
/// `MeshTransformer.scaling(1.2)`.
pub fn bake_wither_skeleton_model() -> BakedEntityModel {
    bake_root_scaled(skeleton_parts(), 1.2, 64, 32)
}

/// Vanilla `ModelLayers.WITHER_SKELETON_ARMOR`: humanoid armor at the wither
/// skeleton's 1.2 scale.
pub fn bake_wither_skeleton_armor_model(slot: HumanoidArmorSlot) -> BakedEntityModel {
    bake_root_scaled(humanoid_armor_parts(slot), 1.2, 64, 32)
}

/// Stray/bogged clothing (`SkeletonClothingLayer`): the thick humanoid mesh
/// inflated by `g`, worn over the thin skeleton bones. 64×32 sheet.
pub(super) fn skeleton_clothing_parts(g: f32) -> Vec<EntityPart> {
    let mut parts = zombie_parts();
    inflate(&mut parts, g);
    parts
}

pub fn bake_skeleton_clothing_model(g: f32) -> BakedEntityModel {
    bake_model(skeleton_clothing_parts(g), 64, 32)
}

/// The six mushroom quads on a bogged's head, three crossed pairs at 45/135
/// degrees (vanilla `BoggedModel`; the empty `mushrooms` container part is
/// flattened away, angle literals are pi/4, 3pi/4 and -pi/2 rounded to f32).
/// Sheared keeps the parts with no cubes so every bogged model shares one
/// part order.
pub(super) fn mushroom_parts(sheared: bool) -> Vec<EntityPart> {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
    // (name, first index, texOffs, origin y, pivot, laid flat on the back)
    let pairs = [
        (
            "red_mushroom",
            1,
            (50, 16),
            -3.0,
            Vec3::new(3.0, -8.0, 3.0),
            false,
        ),
        (
            "brown_mushroom",
            1,
            (50, 22),
            -3.0,
            Vec3::new(-3.0, -8.0, -3.0),
            false,
        ),
        (
            "brown_mushroom",
            3,
            (50, 28),
            -4.0,
            Vec3::new(-2.0, -1.0, 4.0),
            true,
        ),
    ];
    let mut parts = Vec::with_capacity(6);
    for (name, first, uv, origin_y, pivot, flat) in pairs {
        for (i, angle) in [FRAC_PI_4, 3.0 * FRAC_PI_4].into_iter().enumerate() {
            let rot = if flat {
                Vec3::new(-FRAC_PI_2, 0.0, angle)
            } else {
                Vec3::new(0.0, angle, 0.0)
            };
            let cubes = if sheared {
                vec![]
            } else {
                vec![vbox(uv, (-3.0, origin_y, 0.0), (6.0, 4.0, 0.0))]
            };
            parts.push(EntityPart {
                default_rotation: rot,
                ..vpart(&format!("{name}_{}", first + i), Some(0), pivot, cubes)
            });
        }
    }
    parts
}

pub fn bake_bogged_model(sheared: bool) -> BakedEntityModel {
    let mut parts = skeleton_parts();
    parts.extend(mushroom_parts(sheared));
    bake_model(parts, 64, 32)
}

/// Bogged clothing padded with the empty mushroom parts (overlay part order
/// must match the base's).
pub fn bake_bogged_clothing_model() -> BakedEntityModel {
    let mut parts = skeleton_clothing_parts(0.2);
    parts.extend(mushroom_parts(true));
    bake_model(parts, 64, 32)
}

/// Creeper: head + upright body + four legs, animated as a quadruped
/// (`CreeperModel.createBodyLayer`). 64×32 sheet.
pub fn bake_creeper_model() -> BakedEntityModel {
    let mut parts = vec![
        EntityPart {
            name: "head".into(),
            offset: Vec3::new(0.0, 6.0, 0.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-4.0, -8.0, -4.0),
                size: Vec3::new(8.0, 8.0, 8.0),
                tex_offset: (0, 0),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "body".into(),
            offset: Vec3::new(0.0, 6.0, 0.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-4.0, 0.0, -2.0),
                size: Vec3::new(8.0, 12.0, 4.0),
                tex_offset: (16, 16),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
    ];
    let leg = ModelCube {
        origin: Vec3::new(-2.0, 0.0, -2.0),
        size: Vec3::new(4.0, 6.0, 4.0),
        tex_offset: (0, 16),
        deformation: 0.0,
        mirror: false,
    };
    parts.extend(quadruped_legs(2.0, 18.0, -4.0, 4.0, leg, leg));
    bake_model(parts, 64, 32)
}
