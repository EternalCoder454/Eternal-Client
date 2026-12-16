//! Squid, bat, cod, salmon, tropical fish and pufferfish models.

#[allow(unused_imports)]
use super::*;

/// The eight tentacles shared by both squid meshes (vanilla `SquidModel`'s
/// placement loop; the yRot values are deliberately unwrapped).
pub(super) fn squid_tentacles(radius: f32, y: f32, cube: ModelCube) -> Vec<EntityPart> {
    use std::f32::consts::{FRAC_PI_2, PI};
    (0..8)
        .map(|i| {
            let angle = i as f32 * PI * 2.0 / 8.0;
            EntityPart {
                default_rotation: Vec3::new(0.0, i as f32 * PI * -2.0 / 8.0 + FRAC_PI_2, 0.0),
                ..vpart(
                    &format!("tentacle{i}"),
                    None,
                    Vec3::new(angle.cos() * radius, y, angle.sin() * radius),
                    vec![cube],
                )
            }
        })
        .collect()
}

/// Vanilla `SquidModel`, 64x32, shared by squid and glow squid.
pub fn bake_squid_model() -> BakedEntityModel {
    let mut parts = vec![vpart(
        "body",
        None,
        Vec3::new(0.0, 8.0, 0.0),
        vec![ModelCube {
            deformation: 0.02,
            ..vbox((0, 0), (-6.0, -8.0, -6.0), (12.0, 16.0, 12.0))
        }],
    )];
    parts.extend(squid_tentacles(
        5.0,
        15.0,
        vbox((48, 0), (-1.0, 0.0, -1.0), (2.0, 18.0, 2.0)),
    ));
    bake_model(parts, 64, 32)
}

/// Vanilla `BabySquidModel`, 32x32 dedicated mesh (the 0.5 baby transformer
/// exists in vanilla but is unused).
pub fn bake_baby_squid_model() -> BakedEntityModel {
    let mut parts = vec![vpart(
        "body",
        None,
        Vec3::new(0.0, 13.0, 0.0),
        vec![vbox((0, 0), (-4.0, -5.0, -4.0), (8.0, 10.0, 8.0))],
    )];
    parts.extend(squid_tentacles(
        3.0,
        18.5,
        vbox((0, 18), (-1.0, -0.5, -1.0), (2.0, 6.0, 2.0)),
    ));
    bake_model(parts, 32, 32)
}

/// Vanilla `BatModel`, 32x32: six of the nine parts are zero-depth quads
/// with distinct front/back UVs — the bat renders through the backface-culled
/// pipeline (vanilla `entityCutoutCull`) so the coplanar pairs don't fight.
pub(super) fn bat_parts() -> Vec<EntityPart> {
    vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 17.0, 0.0),
            vec![vbox((0, 0), (-1.5, 0.0, -1.0), (3.0, 5.0, 2.0))],
        ),
        vpart(
            "head",
            None,
            Vec3::new(0.0, 17.0, 0.0),
            vec![vbox((0, 7), (-2.0, -3.0, -1.0), (4.0, 3.0, 2.0))],
        ),
        vpart(
            "right_ear",
            Some(1),
            Vec3::new(-1.5, -2.0, 0.0),
            vec![vbox((1, 15), (-2.5, -4.0, 0.0), (3.0, 5.0, 0.0))],
        ),
        vpart(
            "left_ear",
            Some(1),
            Vec3::new(1.1, -3.0, 0.0),
            vec![vbox((8, 15), (-0.1, -3.0, 0.0), (3.0, 5.0, 0.0))],
        ),
        vpart(
            "right_wing",
            Some(0),
            Vec3::new(-1.5, 0.0, 0.0),
            vec![vbox((12, 0), (-2.0, -2.0, 0.0), (2.0, 7.0, 0.0))],
        ),
        vpart(
            "right_wing_tip",
            Some(4),
            Vec3::new(-2.0, 0.0, 0.0),
            vec![vbox((16, 0), (-6.0, -2.0, 0.0), (6.0, 8.0, 0.0))],
        ),
        vpart(
            "left_wing",
            Some(0),
            Vec3::new(1.5, 0.0, 0.0),
            vec![vbox((12, 7), (0.0, -2.0, 0.0), (2.0, 7.0, 0.0))],
        ),
        vpart(
            "left_wing_tip",
            Some(6),
            Vec3::new(2.0, 0.0, 0.0),
            vec![vbox((16, 8), (0.0, -2.0, 0.0), (6.0, 8.0, 0.0))],
        ),
        vpart(
            "feet",
            Some(0),
            Vec3::new(0.0, 5.0, 0.0),
            vec![vbox((16, 16), (-1.5, 0.0, 0.0), (3.0, 2.0, 0.0))],
        ),
    ]
}

pub fn bake_bat_model() -> BakedEntityModel {
    bake_model(bat_parts(), 32, 32)
}

/// Vanilla `CodModel`, 32x32.
pub fn bake_cod_model() -> BakedEntityModel {
    use std::f32::consts::FRAC_PI_4;
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 22.0, 0.0),
            vec![vbox((0, 0), (-1.0, -2.0, 0.0), (2.0, 4.0, 7.0))],
        ),
        vpart(
            "head",
            None,
            Vec3::new(0.0, 22.0, 0.0),
            vec![vbox((11, 0), (-1.0, -2.0, -3.0), (2.0, 4.0, 3.0))],
        ),
        vpart(
            "nose",
            None,
            Vec3::new(0.0, 22.0, -3.0),
            vec![vbox((0, 0), (-1.0, -2.0, -1.0), (2.0, 3.0, 1.0))],
        ),
        EntityPart {
            default_rotation: Vec3::new(0.0, 0.0, -FRAC_PI_4),
            ..vpart(
                "right_fin",
                None,
                Vec3::new(-1.0, 23.0, 0.0),
                vec![vbox((22, 1), (-2.0, 0.0, -1.0), (2.0, 0.0, 2.0))],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(0.0, 0.0, FRAC_PI_4),
            ..vpart(
                "left_fin",
                None,
                Vec3::new(1.0, 23.0, 0.0),
                vec![vbox((22, 4), (0.0, 0.0, -1.0), (2.0, 0.0, 2.0))],
            )
        },
        vpart(
            "tail_fin",
            None,
            Vec3::new(0.0, 22.0, 7.0),
            vec![vbox((22, 3), (0.0, -2.0, 0.0), (0.0, 4.0, 4.0))],
        ),
        vpart(
            "top_fin",
            None,
            Vec3::new(0.0, 20.0, 0.0),
            vec![vbox((20, -6), (0.0, -1.0, -1.0), (0.0, 1.0, 6.0))],
        ),
    ];
    bake_model(parts, 32, 32)
}

/// Vanilla `SalmonModel`, 32x32; the back fins ride `body_back` so the tail
/// wobble carries them. Baked at 0.5 / 1.0 / 1.5 root scale for the size
/// variants (`SalmonModel.SMALL_TRANSFORMER` / `LARGE_TRANSFORMER`).
pub(super) fn salmon_parts() -> Vec<EntityPart> {
    use std::f32::consts::FRAC_PI_4;
    vec![
        vpart(
            "body_front",
            None,
            Vec3::new(0.0, 20.0, -7.2),
            vec![vbox((0, 0), (-1.5, -2.5, 0.0), (3.0, 5.0, 8.0))],
        ),
        vpart(
            "body_back",
            None,
            Vec3::new(0.0, 20.0, 0.8000002),
            vec![vbox((0, 13), (-1.5, -2.5, 0.0), (3.0, 5.0, 8.0))],
        ),
        vpart(
            "head",
            None,
            Vec3::new(0.0, 20.0, -7.2),
            vec![vbox((22, 0), (-1.0, -2.0, -3.0), (2.0, 4.0, 3.0))],
        ),
        vpart(
            "back_fin",
            Some(1),
            Vec3::new(0.0, 0.0, 8.0),
            vec![vbox((20, 10), (0.0, -2.5, 0.0), (0.0, 5.0, 6.0))],
        ),
        vpart(
            "top_front_fin",
            Some(0),
            Vec3::new(0.0, -4.5, 5.0),
            vec![vbox((2, 1), (0.0, 0.0, 0.0), (0.0, 2.0, 3.0))],
        ),
        vpart(
            "top_back_fin",
            Some(1),
            Vec3::new(0.0, -4.5, -1.0),
            vec![vbox((0, 2), (0.0, 0.0, 0.0), (0.0, 2.0, 4.0))],
        ),
        EntityPart {
            default_rotation: Vec3::new(0.0, 0.0, -FRAC_PI_4),
            ..vpart(
                "right_fin",
                None,
                Vec3::new(-1.5, 21.5, -7.2),
                vec![vbox((-4, 0), (-2.0, 0.0, 0.0), (2.0, 0.0, 2.0))],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(0.0, 0.0, FRAC_PI_4),
            ..vpart(
                "left_fin",
                None,
                Vec3::new(1.5, 21.5, -7.2),
                vec![vbox((0, 0), (0.0, 0.0, 0.0), (2.0, 0.0, 2.0))],
            )
        },
    ]
}

pub fn bake_salmon_model(scale: f32) -> BakedEntityModel {
    bake_root_scaled(salmon_parts(), scale, 32, 32)
}

/// Vanilla `TropicalFishSmallModel` / `TropicalFishLargeModel` (shape A / B),
/// 32x32. `g` is the 0.008 pattern-layer inflate. The small mesh carries a
/// cubeless `bottom_fin` so both shapes (and their pattern overlays) share
/// one part order (`assert_part_order_matches`).
pub(super) fn tropical_fish_parts(large: bool, g: f32) -> Vec<EntityPart> {
    use std::f32::consts::FRAC_PI_4;
    let cube = |uv: (i32, i32), origin: (f32, f32, f32), size: (f32, f32, f32)| ModelCube {
        deformation: g,
        ..vbox(uv, origin, size)
    };
    if large {
        vec![
            vpart(
                "body",
                None,
                Vec3::new(0.0, 19.0, 0.0),
                vec![cube((0, 20), (-1.0, -3.0, -3.0), (2.0, 6.0, 6.0))],
            ),
            vpart(
                "tail",
                None,
                Vec3::new(0.0, 19.0, 3.0),
                vec![cube((21, 16), (0.0, -3.0, 0.0), (0.0, 6.0, 5.0))],
            ),
            EntityPart {
                default_rotation: Vec3::new(0.0, FRAC_PI_4, 0.0),
                ..vpart(
                    "right_fin",
                    None,
                    Vec3::new(-1.0, 20.0, 0.0),
                    vec![cube((2, 16), (-2.0, 0.0, 0.0), (2.0, 2.0, 0.0))],
                )
            },
            EntityPart {
                default_rotation: Vec3::new(0.0, -FRAC_PI_4, 0.0),
                ..vpart(
                    "left_fin",
                    None,
                    Vec3::new(1.0, 20.0, 0.0),
                    vec![cube((2, 12), (0.0, 0.0, 0.0), (2.0, 2.0, 0.0))],
                )
            },
            vpart(
                "top_fin",
                None,
                Vec3::new(0.0, 16.0, -3.0),
                vec![cube((20, 11), (0.0, -4.0, 0.0), (0.0, 4.0, 6.0))],
            ),
            vpart(
                "bottom_fin",
                None,
                Vec3::new(0.0, 22.0, -3.0),
                vec![cube((20, 21), (0.0, 0.0, 0.0), (0.0, 4.0, 6.0))],
            ),
        ]
    } else {
        vec![
            vpart(
                "body",
                None,
                Vec3::new(0.0, 22.0, 0.0),
                vec![cube((0, 0), (-1.0, -1.5, -3.0), (2.0, 3.0, 6.0))],
            ),
            vpart(
                "tail",
                None,
                Vec3::new(0.0, 22.0, 3.0),
                vec![cube((22, -6), (0.0, -1.5, 0.0), (0.0, 3.0, 6.0))],
            ),
            EntityPart {
                default_rotation: Vec3::new(0.0, FRAC_PI_4, 0.0),
                ..vpart(
                    "right_fin",
                    None,
                    Vec3::new(-1.0, 22.5, 0.0),
                    vec![cube((2, 16), (-2.0, -1.0, 0.0), (2.0, 2.0, 0.0))],
                )
            },
            EntityPart {
                default_rotation: Vec3::new(0.0, -FRAC_PI_4, 0.0),
                ..vpart(
                    "left_fin",
                    None,
                    Vec3::new(1.0, 22.5, 0.0),
                    vec![cube((2, 12), (0.0, -1.0, 0.0), (2.0, 2.0, 0.0))],
                )
            },
            vpart(
                "top_fin",
                None,
                Vec3::new(0.0, 20.5, -3.0),
                vec![cube((10, -5), (0.0, -3.0, 0.0), (0.0, 3.0, 6.0))],
            ),
            vpart("bottom_fin", None, Vec3::ZERO, vec![]),
        ]
    }
}

pub fn bake_tropical_fish_model(large: bool, g: f32) -> BakedEntityModel {
    bake_model(tropical_fish_parts(large, g), 32, 32)
}

/// Vanilla `PufferfishSmallModel` / `PufferfishMidModel` / `PufferfishBigModel`
/// (puff states 0/1/2), all 32x32.
pub fn bake_pufferfish_model(puff_state: u32) -> BakedEntityModel {
    use std::f32::consts::FRAC_PI_4;
    let rot = |x: f32, y: f32, name: &str, pivot: (f32, f32, f32), cube: ModelCube| EntityPart {
        default_rotation: Vec3::new(x, y, 0.0),
        ..vpart(name, None, Vec3::new(pivot.0, pivot.1, pivot.2), vec![cube])
    };
    let parts = match puff_state {
        0 => vec![
            vpart(
                "body",
                None,
                Vec3::new(0.0, 23.0, 0.0),
                vec![vbox((0, 27), (-1.5, -2.0, -1.5), (3.0, 2.0, 3.0))],
            ),
            vpart(
                "right_eye",
                None,
                Vec3::new(0.0, 20.0, 0.0),
                vec![vbox((24, 6), (-1.5, 0.0, -1.5), (1.0, 1.0, 1.0))],
            ),
            vpart(
                "left_eye",
                None,
                Vec3::new(0.0, 20.0, 0.0),
                vec![vbox((28, 6), (0.5, 0.0, -1.5), (1.0, 1.0, 1.0))],
            ),
            vpart(
                "back_fin",
                None,
                Vec3::new(0.0, 22.0, 1.5),
                vec![vbox((-3, 0), (-1.5, 0.0, 0.0), (3.0, 0.0, 3.0))],
            ),
            vpart(
                "right_fin",
                None,
                Vec3::new(-1.5, 22.0, -1.5),
                vec![vbox((25, 0), (-1.0, 0.0, 0.0), (1.0, 0.0, 2.0))],
            ),
            vpart(
                "left_fin",
                None,
                Vec3::new(1.5, 22.0, -1.5),
                vec![vbox((25, 0), (0.0, 0.0, 0.0), (1.0, 0.0, 2.0))],
            ),
        ],
        1 => vec![
            vpart(
                "body",
                None,
                Vec3::new(0.0, 22.0, 0.0),
                vec![vbox((12, 22), (-2.5, -5.0, -2.5), (5.0, 5.0, 5.0))],
            ),
            vpart(
                "right_blue_fin",
                None,
                Vec3::new(-2.5, 18.0, -1.5),
                vec![vbox((24, 0), (-2.0, 0.0, 0.0), (2.0, 0.0, 2.0))],
            ),
            vpart(
                "left_blue_fin",
                None,
                Vec3::new(2.5, 18.0, -1.5),
                vec![vbox((24, 3), (0.0, 0.0, 0.0), (2.0, 0.0, 2.0))],
            ),
            rot(
                FRAC_PI_4,
                0.0,
                "top_front_fin",
                (0.0, 17.0, -2.5),
                vbox((19, 17), (-2.5, -1.0, 0.0), (5.0, 1.0, 0.0)),
            ),
            rot(
                -FRAC_PI_4,
                0.0,
                "top_back_fin",
                (0.0, 17.0, 2.5),
                vbox((11, 17), (-2.5, -1.0, 0.0), (5.0, 1.0, 0.0)),
            ),
            rot(
                0.0,
                -FRAC_PI_4,
                "right_front_fin",
                (-2.5, 22.0, -2.5),
                vbox((5, 17), (-1.0, -5.0, 0.0), (1.0, 5.0, 0.0)),
            ),
            rot(
                0.0,
                FRAC_PI_4,
                "right_back_fin",
                (-2.5, 22.0, 2.5),
                vbox((9, 17), (-1.0, -5.0, 0.0), (1.0, 5.0, 0.0)),
            ),
            rot(
                0.0,
                -FRAC_PI_4,
                "left_back_fin",
                (2.5, 22.0, 2.5),
                vbox((1, 17), (0.0, -5.0, 0.0), (1.0, 5.0, 0.0)),
            ),
            rot(
                0.0,
                FRAC_PI_4,
                "left_front_fin",
                (2.5, 22.0, -2.5),
                vbox((1, 17), (0.0, -5.0, 0.0), (1.0, 5.0, 0.0)),
            ),
            rot(
                FRAC_PI_4,
                0.0,
                "bottom_back_fin",
                (-2.5, 22.0, 2.5),
                vbox((18, 20), (0.0, 0.0, 0.0), (5.0, 1.0, 0.0)),
            ),
            rot(
                -FRAC_PI_4,
                0.0,
                "bottom_front_fin",
                (0.0, 22.0, -2.5),
                vbox((17, 19), (-2.5, 0.0, 0.0), (5.0, 1.0, 1.0)),
            ),
        ],
        _ => vec![
            vpart(
                "body",
                None,
                Vec3::new(0.0, 22.0, 0.0),
                vec![vbox((0, 0), (-4.0, -8.0, -4.0), (8.0, 8.0, 8.0))],
            ),
            vpart(
                "right_blue_fin",
                None,
                Vec3::new(-4.0, 15.0, -2.0),
                vec![vbox((24, 0), (-2.0, 0.0, -1.0), (2.0, 1.0, 2.0))],
            ),
            vpart(
                "left_blue_fin",
                None,
                Vec3::new(4.0, 15.0, -2.0),
                vec![vbox((24, 3), (0.0, 0.0, -1.0), (2.0, 1.0, 2.0))],
            ),
            rot(
                FRAC_PI_4,
                0.0,
                "top_front_fin",
                (0.0, 14.0, -4.0),
                vbox((15, 17), (-4.0, -1.0, 0.0), (8.0, 1.0, 0.0)),
            ),
            vpart(
                "top_middle_fin",
                None,
                Vec3::new(0.0, 14.0, 0.0),
                vec![vbox((14, 16), (-4.0, -1.0, 0.0), (8.0, 1.0, 1.0))],
            ),
            rot(
                -FRAC_PI_4,
                0.0,
                "top_back_fin",
                (0.0, 14.0, 4.0),
                vbox((23, 18), (-4.0, -1.0, 0.0), (8.0, 1.0, 0.0)),
            ),
            rot(
                0.0,
                -FRAC_PI_4,
                "right_front_fin",
                (-4.0, 22.0, -4.0),
                vbox((5, 17), (-1.0, -8.0, 0.0), (1.0, 8.0, 0.0)),
            ),
            rot(
                0.0,
                FRAC_PI_4,
                "left_front_fin",
                (4.0, 22.0, -4.0),
                vbox((1, 17), (0.0, -8.0, 0.0), (1.0, 8.0, 0.0)),
            ),
            rot(
                -FRAC_PI_4,
                0.0,
                "bottom_front_fin",
                (0.0, 22.0, -4.0),
                vbox((15, 20), (-4.0, 0.0, 0.0), (8.0, 1.0, 0.0)),
            ),
            vpart(
                "bottom_middle_fin",
                None,
                Vec3::new(0.0, 22.0, 0.0),
                vec![vbox((15, 20), (-4.0, 0.0, 0.0), (8.0, 1.0, 0.0))],
            ),
            rot(
                FRAC_PI_4,
                0.0,
                "bottom_back_fin",
                (0.0, 22.0, 4.0),
                vbox((15, 20), (-4.0, 0.0, 0.0), (8.0, 1.0, 0.0)),
            ),
            rot(
                0.0,
                FRAC_PI_4,
                "right_back_fin",
                (-4.0, 22.0, 4.0),
                vbox((9, 17), (-1.0, -8.0, 0.0), (1.0, 8.0, 0.0)),
            ),
            rot(
                0.0,
                -FRAC_PI_4,
                "left_back_fin",
                (4.0, 22.0, 4.0),
                vbox((9, 17), (0.0, -8.0, 0.0), (1.0, 8.0, 0.0)),
            ),
        ],
    };
    bake_model(parts, 32, 32)
}
