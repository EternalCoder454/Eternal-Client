//! Wolf, cat and ocelot models, adult and baby.

#[allow(unused_imports)]
use super::*;

/// Vanilla `AdultWolfModel.createBodyLayer(g)`, 64x32. The `head` and `tail`
/// parts are cubeless pivot containers; look goes on the container while the
/// wet-shake roll and beg tilt go on the `real_*` child.
pub(super) fn wolf_parts(g: f32) -> Vec<EntityPart> {
    let leg = |name: &str, x: f32, z: f32, mirror: bool| {
        vpart(
            name,
            None,
            Vec3::new(x, 16.0, z),
            vec![ModelCube {
                deformation: g,
                mirror,
                ..vbox((0, 18), (0.0, 0.0, -1.0), (2.0, 8.0, 2.0))
            }],
        )
    };
    let cube = |uv: (i32, i32), origin: (f32, f32, f32), size: (f32, f32, f32)| ModelCube {
        deformation: g,
        ..vbox(uv, origin, size)
    };
    vec![
        vpart("head", None, Vec3::new(-1.0, 13.5, -7.0), vec![]),
        vpart(
            "real_head",
            Some(0),
            Vec3::ZERO,
            vec![
                cube((0, 0), (-2.0, -3.0, -2.0), (6.0, 6.0, 4.0)),
                // Both ears share one UV patch (vanilla quirk).
                cube((16, 14), (-2.0, -5.0, 0.0), (2.0, 2.0, 1.0)),
                cube((16, 14), (2.0, -5.0, 0.0), (2.0, 2.0, 1.0)),
                cube((0, 10), (-0.5, -0.001, -5.0), (3.0, 3.0, 4.0)),
            ],
        ),
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_2, 0.0, 0.0),
            ..vpart(
                "body",
                None,
                Vec3::new(0.0, 14.0, 2.0),
                vec![cube((18, 14), (-3.0, -2.0, -3.0), (6.0, 9.0, 6.0))],
            )
        },
        // The mane.
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_2, 0.0, 0.0),
            ..vpart(
                "upper_body",
                None,
                Vec3::new(-1.0, 14.0, -3.0),
                vec![cube((21, 0), (-3.0, -3.0, -3.0), (8.0, 6.0, 7.0))],
            )
        },
        leg("right_hind_leg", -2.5, 7.0, true),
        leg("left_hind_leg", 0.5, 7.0, false),
        leg("right_front_leg", -2.5, -4.0, true),
        leg("left_front_leg", 0.5, -4.0, false),
        EntityPart {
            default_rotation: Vec3::new(0.62831855, 0.0, 0.0),
            ..vpart("tail", None, Vec3::new(-1.0, 12.0, 8.0), vec![])
        },
        vpart(
            "real_tail",
            Some(8),
            Vec3::ZERO,
            vec![cube((9, 18), (0.0, 0.0, -1.0), (2.0, 8.0, 2.0))],
        ),
    ]
}

pub fn bake_wolf_model() -> BakedEntityModel {
    bake_model(wolf_parts(0.0), 64, 32)
}

/// Vanilla `WOLF_ARMOR`:
/// `WolfModel.createMeshDefinition(CubeDeformation(0.2))`.
pub fn bake_wolf_armor_model() -> BakedEntityModel {
    bake_model(wolf_parts(0.2), 64, 32)
}

pub fn bake_wolf_collar_model() -> BakedEntityModel {
    bake_model(wolf_parts(0.0), 64, 32)
}

/// Vanilla `BabyWolfModel`, 32x32 dedicated mesh: head cubes live directly on
/// `head` with separate ear parts, no mane, and the shake targets `head`/`tail`
/// themselves.
pub(super) fn baby_wolf_parts() -> Vec<EntityPart> {
    let leg = |name: &str, x: f32, z: f32, uv: (i32, i32)| {
        vpart(
            name,
            None,
            Vec3::new(x, 21.0, z),
            vec![vbox(uv, (-1.0, 0.0, -1.0), (2.0, 3.0, 2.0))],
        )
    };
    vec![
        vpart(
            "head",
            None,
            Vec3::new(0.0, 18.25, -4.0),
            vec![
                ModelCube {
                    deformation: 0.025,
                    ..vbox((0, 12), (-2.99, -3.25, -3.0), (6.0, 5.0, 5.0))
                },
                vbox((17, 12), (-1.5, -0.24, -5.0), (3.0, 2.0, 2.0)),
            ],
        ),
        vpart(
            "right_ear",
            Some(0),
            Vec3::new(-2.0, -4.25, -0.5),
            vec![vbox((0, 5), (-1.0, -1.0, -0.5), (2.0, 2.0, 1.0))],
        ),
        vpart(
            "left_ear",
            Some(0),
            Vec3::new(2.0, -4.25, -0.5),
            vec![vbox((20, 5), (-1.0, -1.0, -0.5), (2.0, 2.0, 1.0))],
        ),
        vpart(
            "body",
            None,
            Vec3::new(0.0, 19.0, 0.0),
            vec![vbox((0, 0), (-3.0, -2.0, -4.0), (6.0, 4.0, 8.0))],
        ),
        leg("right_hind_leg", -1.5, 3.0, (0, 22)),
        leg("left_hind_leg", 1.5, 3.0, (8, 22)),
        // The right front leg reuses the body's UV origin (vanilla quirk).
        leg("right_front_leg", -1.5, -3.0, (0, 0)),
        leg("left_front_leg", 1.5, -3.0, (20, 0)),
        EntityPart {
            default_rotation: Vec3::new(-std::f32::consts::FRAC_PI_6, 0.0, 0.0),
            ..vpart("tail", None, Vec3::new(0.0, 19.0, 3.0), vec![])
        },
        EntityPart {
            default_rotation: Vec3::new(-3.1, 0.0, 0.0),
            ..vpart(
                "tail_r1",
                Some(8),
                Vec3::new(0.0, -0.6, 0.2),
                vec![vbox((22, 16), (-1.0, -5.7, -1.0), (2.0, 6.0, 2.0))],
            )
        },
    ]
}

pub fn bake_baby_wolf_model() -> BakedEntityModel {
    bake_model(baby_wolf_parts(), 32, 32)
}

/// Vanilla `AdultFelineModel.createBodyMesh(g)`, 64x32, shared by cat and
/// ocelot. `tail2` keeps its hardcoded -0.02 deformation even in the collar
/// bake. Left/right leg pairs share one UV patch (vanilla quirk).
pub(super) fn feline_parts(g: f32) -> Vec<EntityPart> {
    let cube = |uv: (i32, i32), origin: (f32, f32, f32), size: (f32, f32, f32)| ModelCube {
        deformation: g,
        ..vbox(uv, origin, size)
    };
    let leg = |name: &str, x: f32, y: f32, z: f32, uv: (i32, i32), origin_z: f32, h: f32| {
        vpart(
            name,
            None,
            Vec3::new(x, y, z),
            vec![cube(uv, (-1.0, 0.0, origin_z), (2.0, h, 2.0))],
        )
    };
    vec![
        vpart(
            "head",
            None,
            Vec3::new(0.0, 15.0, -9.0),
            vec![
                cube((0, 0), (-2.5, -2.0, -3.0), (5.0, 4.0, 5.0)),
                cube((0, 24), (-1.5, -0.001, -4.0), (3.0, 2.0, 2.0)),
                cube((0, 10), (-2.0, -3.0, 0.0), (1.0, 1.0, 2.0)),
                cube((6, 10), (1.0, -3.0, 0.0), (1.0, 1.0, 2.0)),
            ],
        ),
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_2, 0.0, 0.0),
            ..vpart(
                "body",
                None,
                Vec3::new(0.0, 12.0, -10.0),
                vec![cube((20, 0), (-2.0, 3.0, -8.0), (4.0, 16.0, 6.0))],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(0.9, 0.0, 0.0),
            ..vpart(
                "tail1",
                None,
                Vec3::new(0.0, 15.0, 8.0),
                vec![cube((0, 15), (-0.5, 0.0, 0.0), (1.0, 8.0, 1.0))],
            )
        },
        vpart(
            "tail2",
            None,
            Vec3::new(0.0, 20.0, 14.0),
            vec![ModelCube {
                deformation: -0.02,
                ..vbox((4, 15), (-0.5, 0.0, 0.0), (1.0, 8.0, 1.0))
            }],
        ),
        leg("left_hind_leg", 1.1, 18.0, 5.0, (8, 13), 1.0, 6.0),
        leg("right_hind_leg", -1.1, 18.0, 5.0, (8, 13), 1.0, 6.0),
        leg("left_front_leg", 1.2, 14.1, -5.0, (40, 0), 0.0, 10.0),
        leg("right_front_leg", -1.2, 14.1, -5.0, (40, 0), 0.0, 10.0),
    ]
}

/// Vanilla `BabyFelineModel`, 32x32 dedicated mesh. `tail2` is kept as an
/// empty part for name parity with the adult.
pub(super) fn baby_feline_parts() -> Vec<EntityPart> {
    let leg = |name: &str, x: f32, z: f32, uv: (i32, i32)| {
        vpart(
            name,
            None,
            Vec3::new(x, 22.0, z),
            vec![vbox(uv, (-0.5, 0.0, -1.0), (1.0, 2.0, 2.0))],
        )
    };
    vec![
        vpart(
            "head",
            None,
            Vec3::new(0.0, 20.0, -3.125),
            vec![
                vbox((0, 0), (-2.5, -3.0, -2.875), (5.0, 4.0, 4.0)),
                vbox((18, 0), (-2.0, -4.0, -0.875), (1.0, 1.0, 2.0)),
                vbox((24, 0), (1.0, -4.0, -0.875), (1.0, 1.0, 2.0)),
                vbox((18, 3), (-1.5, -1.0, -3.875), (3.0, 2.0, 1.0)),
            ],
        ),
        leg("left_front_leg", 1.0, -1.5, (18, 18)),
        leg("right_front_leg", -1.0, -1.5, (12, 18)),
        leg("left_hind_leg", 1.0, 2.5, (18, 22)),
        vpart(
            "body",
            None,
            Vec3::new(0.0, 20.5, 0.5),
            vec![vbox((0, 8), (-2.0, -1.5, -3.5), (4.0, 3.0, 7.0))],
        ),
        leg("right_hind_leg", -1.0, 2.5, (12, 22)),
        EntityPart {
            default_rotation: Vec3::new(-0.567232, 0.0, 0.0),
            ..vpart(
                "tail1",
                None,
                Vec3::new(0.0, 19.107, 3.9151),
                vec![vbox((0, 18), (-0.5, -0.107, 0.0849), (1.0, 1.0, 5.0))],
            )
        },
        vpart("tail2", None, Vec3::ZERO, vec![]),
    ]
}

/// The cat renders the feline mesh under a 0.8 render-time root scale
/// (`AdultCatModel.CAT_TRANSFORMER`); the collar bakes inflate by 0.01 (adult)
/// or scale 1.01 (baby). The unscaled baby base still gets a root part so
/// base and collar share one part order.
pub fn bake_cat_model() -> BakedEntityModel {
    bake_root_scaled(feline_parts(0.0), 0.8, 64, 32)
}

pub fn bake_cat_collar_model() -> BakedEntityModel {
    bake_root_scaled(feline_parts(0.01), 0.8, 64, 32)
}

pub fn bake_baby_cat_model() -> BakedEntityModel {
    bake_root_scaled(baby_feline_parts(), 1.0, 32, 32)
}

pub fn bake_baby_cat_collar_model() -> BakedEntityModel {
    bake_root_scaled(baby_feline_parts(), 1.01, 32, 32)
}

pub fn bake_ocelot_model() -> BakedEntityModel {
    bake_model(feline_parts(0.0), 64, 32)
}

pub fn bake_baby_ocelot_model() -> BakedEntityModel {
    bake_model(baby_feline_parts(), 32, 32)
}
