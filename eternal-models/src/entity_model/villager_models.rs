//! Villager, enderman, slime and witch models, and the box helpers they use.

#[allow(unused_imports)]
use super::*;

/// One vanilla `texOffs(u, v).addBox(origin, size)`.
pub(super) fn vbox(
    tex_offset: (i32, i32),
    origin: (f32, f32, f32),
    size: (f32, f32, f32),
) -> ModelCube {
    ModelCube {
        origin: origin.into(),
        size: size.into(),
        tex_offset,
        deformation: 0.0,
        mirror: false,
    }
}

pub(super) fn vpart(
    name: &str,
    parent: Option<usize>,
    offset: Vec3,
    cubes: Vec<ModelCube>,
) -> EntityPart {
    EntityPart {
        name: name.into(),
        offset,
        default_rotation: Vec3::ZERO,
        cubes,
        parent,
    }
}

/// `vpart` with a `PartPose.offsetAndRotation` rest rotation.
pub(super) fn rotated(part: EntityPart, rotation: Vec3) -> EntityPart {
    EntityPart {
        default_rotation: rotation,
        ..part
    }
}

/// `.mirror()` before `addBox`.
pub(super) fn mirrored(cube: ModelCube) -> ModelCube {
    ModelCube {
        mirror: true,
        ..cube
    }
}

/// A box with `CubeDeformation(g)`.
pub(super) fn deformed(cube: ModelCube, g: f32) -> ModelCube {
    ModelCube {
        deformation: g,
        ..cube
    }
}

#[cfg(test)]
/// Vanilla `Mth.rotLerpRad`.
pub(super) fn rot_lerp_rad(a: f32, from: f32, to: f32) -> f32 {
    use std::f32::consts::PI;
    let mut diff = to - from;
    while diff < -PI {
        diff += PI * 2.0;
    }
    while diff >= PI {
        diff -= PI * 2.0;
    }
    from + a * diff
}

pub(super) fn villager_parts() -> Vec<EntityPart> {
    vec![
        vpart(
            "head",
            None,
            Vec3::ZERO,
            vec![vbox((0, 0), (-4.0, -10.0, -4.0), (8.0, 10.0, 8.0))],
        ),
        vpart(
            "hat",
            Some(0),
            Vec3::ZERO,
            vec![ModelCube {
                deformation: 0.51,
                ..vbox((32, 0), (-4.0, -10.0, -4.0), (8.0, 10.0, 8.0))
            }],
        ),
        EntityPart {
            default_rotation: Vec3::new(-std::f32::consts::FRAC_PI_2, 0.0, 0.0),
            ..vpart(
                "hat_rim",
                Some(1),
                Vec3::ZERO,
                vec![vbox((30, 47), (-8.0, -8.0, -6.0), (16.0, 16.0, 1.0))],
            )
        },
        vpart(
            "nose",
            Some(0),
            Vec3::new(0.0, -2.0, 0.0),
            vec![vbox((24, 0), (-1.0, -1.0, -6.0), (2.0, 4.0, 2.0))],
        ),
        vpart(
            "body",
            None,
            Vec3::ZERO,
            vec![vbox((16, 20), (-4.0, 0.0, -3.0), (8.0, 12.0, 6.0))],
        ),
        vpart(
            "jacket",
            Some(4),
            Vec3::ZERO,
            vec![ModelCube {
                deformation: 0.5,
                ..vbox((0, 38), (-4.0, 0.0, -3.0), (8.0, 20.0, 6.0))
            }],
        ),
        EntityPart {
            default_rotation: Vec3::new(-0.75, 0.0, 0.0),
            ..vpart(
                "arms",
                None,
                Vec3::new(0.0, 3.0, -1.0),
                vec![
                    vbox((44, 22), (-8.0, -2.0, -2.0), (4.0, 8.0, 4.0)),
                    ModelCube {
                        mirror: true,
                        ..vbox((44, 22), (4.0, -2.0, -2.0), (4.0, 8.0, 4.0))
                    },
                    vbox((40, 38), (-4.0, 2.0, -2.0), (8.0, 4.0, 4.0)),
                ],
            )
        },
        vpart(
            "right_leg",
            None,
            Vec3::new(-2.0, 12.0, 0.0),
            vec![vbox((0, 22), (-2.0, 0.0, -2.0), (4.0, 12.0, 4.0))],
        ),
        vpart(
            "left_leg",
            None,
            Vec3::new(2.0, 12.0, 0.0),
            vec![ModelCube {
                mirror: true,
                ..vbox((0, 22), (-2.0, 0.0, -2.0), (4.0, 12.0, 4.0))
            }],
        ),
    ]
}

pub(super) fn baby_villager_parts() -> Vec<EntityPart> {
    // Vanilla's literal is -1.0472 (~ -PI/3 from the Blockbench export).
    let arm_pitch = Vec3::new(-std::f32::consts::FRAC_PI_3, 0.0, 0.0);
    vec![
        vpart("arms", None, Vec3::new(0.0, 17.5, 0.0), vec![]),
        EntityPart {
            default_rotation: arm_pitch,
            ..vpart(
                "right_hand",
                Some(0),
                Vec3::new(-3.0, 1.4025, -0.9599),
                vec![
                    vbox((36, 15), (-1.0, -2.4925, -1.8401), (2.0, 4.0, 2.0)),
                    vbox((16, 15), (5.0, -2.4925, -1.8401), (2.0, 4.0, 2.0)),
                ],
            )
        },
        EntityPart {
            default_rotation: arm_pitch,
            ..vpart(
                "middlearm_r1",
                Some(0),
                Vec3::new(0.0, 0.9024, -1.8175),
                vec![vbox((24, 17), (-2.0, -0.9924, -0.9825), (4.0, 2.0, 2.0))],
            )
        },
        vpart(
            "right_leg",
            None,
            Vec3::new(-1.0, 21.5, 0.0),
            vec![vbox((8, 23), (-1.0, -0.5, -1.0), (2.0, 3.0, 2.0))],
        ),
        vpart(
            "left_leg",
            None,
            Vec3::new(1.0, 21.5, 0.0),
            vec![vbox((0, 23), (-1.0, -0.5, -1.0), (2.0, 3.0, 2.0))],
        ),
        vpart(
            "head",
            None,
            Vec3::new(0.0, 16.0, 0.0),
            vec![vbox((0, 0), (-4.0, -8.0, -3.5), (8.0, 8.0, 7.0))],
        ),
        vpart(
            "hat",
            Some(5),
            Vec3::new(0.0, -4.0, 0.0),
            vec![ModelCube {
                deformation: 0.3,
                ..vbox((0, 30), (-4.0, -4.0, -3.5), (8.0, 8.0, 7.0))
            }],
        ),
        // Unlike the adult model, the baby hat_rim hangs off the head, not the
        // hat.
        vpart(
            "hat_rim",
            Some(5),
            Vec3::new(0.0, -4.5, 0.0),
            vec![vbox((0, 45), (-7.0, -0.5, -6.0), (14.0, 1.0, 12.0))],
        ),
        vpart(
            "nose",
            Some(5),
            Vec3::new(0.0, -2.0, -4.0),
            vec![vbox((23, 0), (-1.0, 0.0, -0.5), (2.0, 2.0, 1.0))],
        ),
        vpart(
            "body",
            None,
            Vec3::new(0.0, 18.75, 0.0),
            vec![vbox((0, 15), (-2.0, -2.75, -1.5), (4.0, 5.0, 3.0))],
        ),
        vpart(
            "bb_main",
            None,
            Vec3::new(0.5, 24.0, 0.0),
            vec![ModelCube {
                deformation: 0.2,
                ..vbox((16, 21), (-2.5, -8.0, -1.5), (4.0, 6.0, 3.0))
            }],
        ),
    ]
}

/// Vanilla `VillagerModel.createNoHatModel`:
/// `clearChild("head").clearRecursively()` empties the cubes of the whole head
/// subtree (head, hat, hat_rim, nose) while keeping the parts, so part order
/// still matches the full model.
pub(super) fn clear_head_subtree(parts: &mut [EntityPart]) {
    for part in parts {
        if matches!(part.name.as_str(), "head" | "hat" | "hat_rim" | "nose") {
            part.cubes.clear();
        }
    }
}

/// Vanilla `villagerLikeScale` (`LayerDefinitions`): the adult layers bake
/// with the roots scaled 0.9375 and their poses adjusted to keep feet
/// grounded (`PartPose.scaled(f).translated(0, 24.016 * (1 - f), 0)`).
pub(super) const VILLAGER_SCALE: f32 = 0.9375;

/// Bakes with vanilla's `MeshTransformer.scaling(factor)` applied to the
/// roots only: the transform chain propagates a root's scale to child pivots
/// and geometry like vanilla's pose stack (children would double-scale).
// TODO: pre-scaling pivots leaves runtime `PartAnim` translations unscaled
// (vanilla scales the whole tree from the root); converge the remaining
// callers onto `bake_root_scaled` and delete this.
pub(super) fn bake_scaled(mut parts: Vec<EntityPart>, factor: f32, tex_h: u32) -> BakedEntityModel {
    let mut scales = Vec::with_capacity(parts.len());
    for part in parts.iter_mut() {
        let is_root = part.parent.is_none();
        if is_root {
            part.offset =
                part.offset * factor + Vec3::new(0.0, MODEL_REBASE_Y * (1.0 - factor), 0.0);
        }
        scales.push(if is_root { factor } else { 1.0 });
    }
    let mut model = bake_model(parts, 64, tex_h);
    model.part_scales = scales;
    model
}

pub fn bake_villager_model(no_hat: bool) -> BakedEntityModel {
    let mut parts = villager_parts();
    if no_hat {
        clear_head_subtree(&mut parts);
    }
    bake_scaled(parts, VILLAGER_SCALE, 64)
}

pub fn bake_baby_villager_model(no_hat: bool) -> BakedEntityModel {
    let mut parts = baby_villager_parts();
    if no_hat {
        clear_head_subtree(&mut parts);
    }
    bake_model(parts, 64, 64)
}

/// Vanilla `EndermanModel`: `HumanoidModel.createMesh` output is fully
/// replaced, so only the literal parts below matter. The hat stays a separate
/// child part (unlike the flattened player/zombie hats): the creepy pose
/// shifts the head up and the hat back down so the inset overlay keeps its
/// place. The feet sink ~1px into the ground -- vanilla.
pub fn bake_enderman_model() -> BakedEntityModel {
    let limb = |name: &str, pivot: Vec3, origin_y: f32, mirror: bool| {
        vpart(
            name,
            None,
            pivot,
            vec![ModelCube {
                mirror,
                ..vbox((56, 0), (-1.0, origin_y, -1.0), (2.0, 30.0, 2.0))
            }],
        )
    };
    let parts = vec![
        vpart(
            "head",
            None,
            Vec3::new(0.0, -13.0, 0.0),
            vec![vbox((0, 0), (-4.0, -8.0, -4.0), (8.0, 8.0, 8.0))],
        ),
        vpart(
            "hat",
            Some(0),
            Vec3::ZERO,
            vec![ModelCube {
                deformation: -0.5,
                ..vbox((0, 16), (-4.0, -8.0, -4.0), (8.0, 8.0, 8.0))
            }],
        ),
        vpart(
            "body",
            None,
            Vec3::new(0.0, -14.0, 0.0),
            vec![vbox((32, 16), (-4.0, 0.0, -2.0), (8.0, 12.0, 4.0))],
        ),
        limb("right_arm", Vec3::new(-5.0, -12.0, 0.0), -2.0, false),
        limb("left_arm", Vec3::new(5.0, -12.0, 0.0), -2.0, true),
        limb("right_leg", Vec3::new(-2.0, -5.0, 0.0), 0.0, false),
        limb("left_leg", Vec3::new(2.0, -5.0, 0.0), 0.0, true),
    ];
    bake_model(parts, 64, 32)
}

/// Vanilla `SlimeModel.createInnerBodyLayer`: the gel core with eyes and
/// mouth. All parts are static; size and squish scale the whole entity via
/// the render-info body transform.
pub fn bake_slime_inner_model() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "cube",
            None,
            Vec3::ZERO,
            vec![vbox((0, 16), (-3.0, 17.0, -3.0), (6.0, 6.0, 6.0))],
        ),
        // Eyes and mouth poke past the cube faces (z -3.5, x beyond +-3) to
        // avoid z-fighting.
        vpart(
            "right_eye",
            None,
            Vec3::ZERO,
            vec![vbox((32, 0), (-3.25, 18.0, -3.5), (2.0, 2.0, 2.0))],
        ),
        vpart(
            "left_eye",
            None,
            Vec3::ZERO,
            vec![vbox((32, 4), (1.25, 18.0, -3.5), (2.0, 2.0, 2.0))],
        ),
        vpart(
            "mouth",
            None,
            Vec3::ZERO,
            vec![vbox((32, 8), (0.0, 21.0, -3.5), (1.0, 1.0, 1.0))],
        ),
    ];
    bake_model(parts, 64, 32)
}

/// Vanilla `SlimeModel.createOuterBodyLayer`: the translucent shell (its
/// alpha lives in the texture). Padded with empty parts so the part list
/// matches the inner model (`assert_part_order_matches` shares anim indices).
pub fn bake_slime_outer_model() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "cube",
            None,
            Vec3::ZERO,
            vec![vbox((0, 0), (-4.0, 16.0, -4.0), (8.0, 8.0, 8.0))],
        ),
        vpart("right_eye", None, Vec3::ZERO, vec![]),
        vpart("left_eye", None, Vec3::ZERO, vec![]),
        vpart("mouth", None, Vec3::ZERO, vec![]),
    ];
    bake_model(parts, 64, 32)
}

/// Vanilla `WitchModel`: `VillagerModel.createBodyModel()` with the hat
/// replaced by the witch's stacked cone, a mole added to the nose, and a
/// 64x128 sheet. The villager `hat_rim` survives vanilla's child merge but
/// its witch.png region is fully transparent, so its cubes are dropped.
pub(super) fn witch_parts() -> Vec<EntityPart> {
    let mut parts = villager_parts();
    let head = part_index(&parts, "head");
    let hat = part_index(&parts, "hat");
    let nose = part_index(&parts, "nose");
    parts[hat] = vpart(
        "hat",
        Some(head),
        Vec3::new(-5.0, -10.03125, -5.0),
        vec![vbox((0, 64), (0.0, 0.0, 0.0), (10.0, 2.0, 10.0))],
    );
    let hat_rim = part_index(&parts, "hat_rim");
    parts[hat_rim].cubes.clear();
    // The cone stacks parent hat -> hat2 -> hat3 -> hat4; the appended parts
    // land at indices n, n+1, n+2.
    let n = parts.len();
    parts.extend([
        EntityPart {
            default_rotation: Vec3::new(-0.05235988, 0.0, 0.02617994),
            ..vpart(
                "hat2",
                Some(hat),
                Vec3::new(1.75, -4.0, 2.0),
                vec![vbox((0, 76), (0.0, 0.0, 0.0), (7.0, 4.0, 7.0))],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(-0.10471976, 0.0, 0.05235988),
            ..vpart(
                "hat3",
                Some(n),
                Vec3::new(1.75, -4.0, 2.0),
                vec![vbox((0, 87), (0.0, 0.0, 0.0), (4.0, 4.0, 4.0))],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(-0.20943952, 0.0, 0.10471976),
            ..vpart(
                "hat4",
                Some(n + 1),
                Vec3::new(1.75, -2.0, 2.0),
                vec![ModelCube {
                    deformation: 0.25,
                    ..vbox((0, 95), (0.0, 0.0, 0.0), (1.0, 2.0, 1.0))
                }],
            )
        },
        // The mole samples the unused top-left corner of the head texture.
        vpart(
            "mole",
            Some(nose),
            Vec3::new(0.0, -2.0, 0.0),
            vec![ModelCube {
                deformation: -0.25,
                ..vbox((0, 0), (0.0, 3.0, -6.75), (1.0, 1.0, 1.0))
            }],
        ),
    ]);
    parts
}

pub fn bake_witch_model() -> BakedEntityModel {
    bake_scaled(witch_parts(), VILLAGER_SCALE, 128)
}
