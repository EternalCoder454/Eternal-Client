//! Horse, undead horse and donkey models, adult and baby.

#[allow(unused_imports)]
use super::*;

/// Vanilla `AbstractEquineModel.createBodyMesh(NONE)`, 64x64 (shared by
/// horse, donkey/mule, skeleton/zombie horse). The body's 0.05 and the ears'
/// -0.001 deformations are hardcoded in vanilla.
pub(super) fn equine_parts() -> Vec<EntityPart> {
    let leg = |name: &str, x: f32, z: f32, origin: (f32, f32, f32), mirror: bool| {
        vpart(
            name,
            None,
            Vec3::new(x, 14.0, z),
            vec![ModelCube {
                mirror,
                ..vbox((48, 21), origin, (4.0, 11.0, 4.0))
            }],
        )
    };
    vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 11.0, 5.0),
            vec![ModelCube {
                deformation: 0.05,
                ..vbox((0, 32), (-5.0, -8.0, -17.0), (10.0, 10.0, 22.0))
            }],
        ),
        // The neck; look and the eat/rear poses drive this part.
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_6, 0.0, 0.0),
            ..vpart(
                "head_parts",
                None,
                Vec3::new(0.0, 4.0, -12.0),
                vec![vbox((0, 35), (-2.05, -6.0, -2.0), (4.0, 12.0, 7.0))],
            )
        },
        vpart(
            "head",
            Some(1),
            Vec3::ZERO,
            vec![vbox((0, 13), (-3.0, -11.0, -2.0), (6.0, 5.0, 7.0))],
        ),
        vpart(
            "mane",
            Some(1),
            Vec3::ZERO,
            vec![vbox((56, 36), (-1.0, -11.0, 5.01), (2.0, 16.0, 2.0))],
        ),
        vpart(
            "upper_mouth",
            Some(1),
            Vec3::ZERO,
            vec![vbox((0, 25), (-2.0, -11.0, -7.0), (4.0, 5.0, 5.0))],
        ),
        leg("left_hind_leg", 4.0, 7.0, (-3.0, -1.01, -1.0), true),
        leg("right_hind_leg", -4.0, 7.0, (-1.0, -1.01, -1.0), false),
        leg("left_front_leg", 4.0, -10.0, (-3.0, -1.01, -1.9), true),
        leg("right_front_leg", -4.0, -10.0, (-1.0, -1.01, -1.9), false),
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_6, 0.0, 0.0),
            ..vpart(
                "tail",
                Some(0),
                Vec3::new(0.0, -5.0, 2.0),
                vec![vbox((42, 36), (-1.5, 0.0, 0.0), (3.0, 14.0, 4.0))],
            )
        },
        vpart(
            "left_ear",
            Some(2),
            Vec3::ZERO,
            vec![ModelCube {
                deformation: -0.001,
                ..vbox((19, 16), (0.55, -13.0, 4.0), (2.0, 3.0, 1.0))
            }],
        ),
        vpart(
            "right_ear",
            Some(2),
            Vec3::ZERO,
            vec![ModelCube {
                deformation: -0.001,
                ..vbox((19, 16), (-2.55, -13.0, 4.0), (2.0, 3.0, 1.0))
            }],
        ),
    ]
}

pub fn bake_horse_model() -> BakedEntityModel {
    // `ModelLayers.HORSE` runs through `MeshTransformer.scaling(1.1)`; the
    // skeleton/zombie horses use the same mesh UNSCALED. The root-scaled
    // form keeps `setupAnim`'s pivot offsets in scaled space like vanilla
    // (`bake_scaled` pre-scales pivots, leaving runtime deltas unscaled).
    bake_root_scaled(equine_parts(), 1.1, 64, 64)
}

pub fn bake_undead_horse_model() -> BakedEntityModel {
    bake_model(equine_parts(), 64, 64)
}

/// Vanilla `AbstractEquineModel.createBodyMesh(g)`: `g` inflates the head,
/// mane, mouth, legs and tail; the body keeps its 0.05, the neck none and
/// the ears their -0.001.
fn equine_parts_deformed(g: f32) -> Vec<EntityPart> {
    let mut parts = equine_parts();
    for part in &mut parts {
        if matches!(
            part.name.as_str(),
            "head"
                | "mane"
                | "upper_mouth"
                | "left_hind_leg"
                | "right_hind_leg"
                | "left_front_leg"
                | "right_front_leg"
                | "tail"
        ) {
            for cube in &mut part.cubes {
                cube.deformation += g;
            }
        }
    }
    parts
}

/// Vanilla `HORSE_ARMOR`: `createBodyMesh(CubeDeformation(0.1))`, scaled as
/// the horse it covers.
pub fn bake_horse_armor_model() -> BakedEntityModel {
    bake_root_scaled(equine_parts_deformed(0.1), 1.1, 64, 64)
}

/// Vanilla `EquineSaddleModel.createSaddleLayer`: the body mesh's parts keep
/// their pivots but lose their cubes, and carry the saddle, the bit and,
/// while ridden (`setupAnim`'s `ridingParts`), the reins.
fn equine_saddle_parts(mut parts: Vec<EntityPart>, ridden: bool) -> Vec<EntityPart> {
    let index = |parts: &[EntityPart], name: &str| {
        parts
            .iter()
            .position(|p| p.name == name)
            .expect("equine mesh part")
    };
    let (body, head_parts, head) = (
        index(&parts, "body"),
        index(&parts, "head_parts"),
        index(&parts, "head"),
    );
    for part in &mut parts {
        part.cubes.clear();
    }
    let deformed = |cube: ModelCube, g: f32| ModelCube {
        deformation: g,
        ..cube
    };
    parts.push(vpart(
        "saddle",
        Some(body),
        Vec3::ZERO,
        vec![deformed(
            vbox((26, 0), (-5.0, -8.0, -9.0), (10.0, 9.0, 9.0)),
            0.5,
        )],
    ));
    parts.push(vpart(
        "left_saddle_mouth",
        Some(head),
        Vec3::ZERO,
        vec![vbox((29, 5), (2.0, -9.0, -6.0), (1.0, 2.0, 2.0))],
    ));
    parts.push(vpart(
        "right_saddle_mouth",
        Some(head),
        Vec3::ZERO,
        vec![vbox((29, 5), (-3.0, -9.0, -6.0), (1.0, 2.0, 2.0))],
    ));
    let line = |name: &str, x: f32| EntityPart {
        default_rotation: Vec3::new(-std::f32::consts::FRAC_PI_6, 0.0, 0.0),
        ..vpart(
            name,
            Some(head_parts),
            Vec3::ZERO,
            if ridden {
                vec![vbox((32, 2), (x, -6.0, -8.0), (0.0, 3.0, 16.0))]
            } else {
                vec![]
            },
        )
    };
    parts.push(line("left_saddle_line", 3.1));
    parts.push(line("right_saddle_line", -3.1));
    parts.push(vpart(
        "head_saddle",
        Some(head_parts),
        Vec3::ZERO,
        vec![deformed(
            vbox((1, 1), (-3.0, -11.0, -1.9), (6.0, 5.0, 6.0)),
            0.22,
        )],
    ));
    parts.push(vpart(
        "mouth_saddle_wrap",
        Some(head_parts),
        Vec3::ZERO,
        vec![deformed(
            vbox((19, 0), (-2.0, -11.0, -4.0), (4.0, 5.0, 2.0)),
            0.2,
        )],
    ));
    parts
}

/// Vanilla `HORSE_SADDLE` and its kin: the saddle, bit and reins at the
/// size of the equine wearing them (horse 1.1, donkey 0.87, mule 0.92, the
/// undead horses 1), unridden and ridden.
pub fn bake_equine_saddle_model(scale: f32, donkey: bool, ridden: bool) -> BakedEntityModel {
    let parts = if donkey {
        donkey_parts(false)
    } else {
        equine_parts()
    };
    bake_root_scaled(equine_saddle_parts(parts, ridden), scale, 64, 64)
}

/// Vanilla `DonkeyModel.modifyMesh`: donkey ears replace the horse ears and
/// two chest boxes hang off the body. `chest` false keeps the chest parts
/// with no cubes so both variants share one part order.
pub(super) fn donkey_parts(chest: bool) -> Vec<EntityPart> {
    let mut parts = equine_parts();
    let ear = |name: &str, x: f32, z_rot: f32| EntityPart {
        default_rotation: vanilla_rot(0.2617994, 0.0, z_rot),
        ..vpart(
            name,
            Some(2),
            Vec3::new(x, -10.0, 4.0),
            vec![vbox((0, 12), (-1.0, -7.0, 0.0), (2.0, 7.0, 1.0))],
        )
    };
    for replacement in [
        ear("left_ear", 1.25, 0.2617994),
        ear("right_ear", -1.25, -0.2617994),
    ] {
        let i = parts
            .iter()
            .position(|p| p.name == replacement.name)
            .expect("equine mesh has both ears");
        parts[i] = replacement;
    }
    let chest_part = |name: &str, x: f32, y_rot: f32| EntityPart {
        default_rotation: Vec3::new(0.0, y_rot, 0.0),
        ..vpart(
            name,
            Some(0),
            Vec3::new(x, -8.0, 0.0),
            if chest {
                vec![vbox((26, 21), (-4.0, 0.0, -2.0), (8.0, 8.0, 3.0))]
            } else {
                vec![]
            },
        )
    };
    parts.push(chest_part("left_chest", 6.0, -std::f32::consts::FRAC_PI_2));
    parts.push(chest_part("right_chest", -6.0, std::f32::consts::FRAC_PI_2));
    parts
}

pub fn bake_donkey_model(scale: f32, chest: bool) -> BakedEntityModel {
    bake_root_scaled(donkey_parts(chest), scale, 64, 64)
}

/// Vanilla `BabyHorseModel.createBabyMesh(NONE)`, 64x64 dedicated mesh — no
/// mane or upper mouth.
pub(super) fn baby_horse_parts() -> Vec<EntityPart> {
    let leg = |name: &str, x: f32, z: f32, uv: (i32, i32)| {
        vpart(
            name,
            None,
            Vec3::new(x, 16.0, z),
            vec![vbox(uv, (-1.5, -1.0, -1.5), (3.0, 9.0, 3.0))],
        )
    };
    vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 12.5, 0.0),
            vec![vbox((0, 13), (-4.0, -3.5, -7.0), (8.0, 7.0, 14.0))],
        ),
        EntityPart {
            default_rotation: Vec3::new(-0.7418, 0.0, 0.0),
            ..vpart(
                "tail",
                Some(0),
                Vec3::new(0.0, -1.0, 7.0),
                vec![vbox((24, 34), (-1.5, -1.5, -1.0), (3.0, 3.0, 8.0))],
            )
        },
        leg("left_hind_leg", 2.4, 5.4, (12, 46)),
        leg("right_hind_leg", -2.4, 5.4, (0, 46)),
        leg("left_front_leg", 2.4, -5.4, (12, 34)),
        leg("right_front_leg", -2.4, -5.4, (0, 34)),
        EntityPart {
            default_rotation: Vec3::new(0.6109, 0.0, 0.0),
            ..vpart(
                "head_parts",
                None,
                Vec3::new(0.0, 10.0, -6.0),
                vec![vbox((30, 0), (-2.0, -6.0, -2.0), (4.0, 8.0, 4.0))],
            )
        },
        vpart(
            "head",
            Some(6),
            Vec3::new(0.0, -6.0516, -0.2951),
            vec![vbox((0, 0), (-3.0, -3.9484, -6.705), (6.0, 4.0, 9.0))],
        ),
        EntityPart {
            default_rotation: Vec3::new(0.0, 0.0, 0.2618),
            ..vpart(
                "left_ear",
                Some(7),
                Vec3::new(2.0, -4.2484, 1.9451),
                vec![vbox((0, 4), (-1.0, -2.5, -0.8), (2.0, 3.0, 1.0))],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(0.0, 0.0, -0.2618),
            ..vpart(
                "right_ear",
                Some(7),
                Vec3::new(-2.0, -4.2484, 1.645),
                vec![vbox((0, 0), (-1.0, -2.5, -0.5), (2.0, 3.0, 1.0))],
            )
        },
    ]
}

pub fn bake_baby_horse_model() -> BakedEntityModel {
    bake_model(baby_horse_parts(), 64, 64)
}

/// Vanilla `BabyDonkeyModel.createBabyLayer()`, 64x64: everything hangs off
/// `body`, with `_r1` rotation-carrier parts and cubeless chest stubs (baby
/// donkeys/mules never show a chest).
pub(super) fn baby_donkey_parts() -> Vec<EntityPart> {
    let leg = |name: &str, pivot: Vec3, uv: (i32, i32), origin: (f32, f32, f32)| {
        vpart(
            name,
            Some(0),
            pivot,
            vec![vbox(uv, origin, (3.0, 8.0, 3.0))],
        )
    };
    vec![
        vpart(
            "body",
            None,
            Vec3::new(1.0, 14.0, 0.0),
            vec![vbox((0, 13), (-5.0, -3.0, -7.0), (8.0, 6.0, 14.0))],
        ),
        vpart("tail", Some(0), Vec3::new(0.0, -1.5, 6.5), vec![]),
        EntityPart {
            default_rotation: Vec3::new(-0.7418, 0.0, 0.0),
            ..vpart(
                "tail_r1",
                Some(1),
                Vec3::ZERO,
                vec![vbox((24, 33), (-2.5, -1.0, -0.5), (3.0, 3.0, 8.0))],
            )
        },
        leg(
            "left_hind_leg",
            Vec3::new(2.25, 3.5, 5.25),
            (12, 44),
            (-2.5, -1.5, -1.5),
        ),
        leg(
            "right_hind_leg",
            Vec3::new(-2.4, 3.5, 5.4),
            (0, 44),
            (-2.5, -1.5, -1.5),
        ),
        leg(
            "left_front_leg",
            Vec3::new(2.4, 3.5, -5.3),
            (12, 33),
            (-2.5, -1.5, -1.5),
        ),
        leg(
            "right_front_leg",
            Vec3::new(-2.4, 3.5, -5.4),
            (0, 33),
            (-2.5, -1.5, -1.5),
        ),
        vpart("head_parts", Some(0), Vec3::new(0.0, -3.0, -5.0), vec![]),
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_8, 0.0, 0.0),
            ..vpart(
                "neck_r1",
                Some(7),
                Vec3::ZERO,
                vec![vbox((30, 9), (-3.0, -6.0, -3.0), (4.0, 8.0, 4.0))],
            )
        },
        vpart("head", Some(7), Vec3::new(0.0, -5.0, -3.0), vec![]),
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_8, 0.0, 0.0),
            ..vpart(
                "head_r1",
                Some(9),
                Vec3::new(0.0, -1.0, 1.0),
                vec![vbox((0, 0), (-4.0, -3.6, -8.4), (6.0, 4.0, 9.0))],
            )
        },
        EntityPart {
            default_rotation: vanilla_rot(0.48, 0.0, 0.48),
            ..vpart(
                "left_ear",
                Some(9),
                Vec3::new(2.0, -3.5, -1.0),
                vec![vbox((0, 0), (-2.0, -6.5, -0.3), (2.0, 7.0, 1.0))],
            )
        },
        EntityPart {
            default_rotation: vanilla_rot(0.48, 0.0, -0.48),
            ..vpart(
                "right_ear",
                Some(9),
                Vec3::new(-2.0, -3.5, -1.0),
                vec![ModelCube {
                    mirror: true,
                    ..vbox((22, 0), (-2.0, -6.5, -0.3), (2.0, 7.0, 1.0))
                }],
            )
        },
        vpart("right_chest", Some(0), Vec3::new(-1.0, 10.0, 0.0), vec![]),
        vpart("left_chest", Some(0), Vec3::new(-1.0, 10.0, 0.0), vec![]),
    ]
}

pub fn bake_baby_donkey_model() -> BakedEntityModel {
    bake_model(baby_donkey_parts(), 64, 64)
}
