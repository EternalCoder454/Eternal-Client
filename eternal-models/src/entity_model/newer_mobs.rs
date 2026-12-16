//! Breeze, camel, frog, ravager, vex and nautilus models, read from the
//! game's own `createBodyLayer` bytecode by `tools/model-gen/javap_model.py`
//! (regenerate with it rather than editing the boxes by hand), and the
//! keyframe poses of the ones vanilla animates with `AnimationDefinition`s.

use super::keyframes::{KfDeltas, apply_kf_scaled, apply_kf_walk, kf_table};
#[allow(unused_imports)]
use super::*;

/// Vanilla `BreezeModel.createBodyLayer`.
pub fn bake_breeze_model() -> BakedEntityModel {
    let parts = vec![
        vpart("body", None, Vec3::new(0.0, 0.0, 0.0), vec![]),
        vpart("rods", Some(0), Vec3::new(0.0, 8.0, 0.0), vec![]),
        rotated(
            vpart(
                "rod_1",
                Some(1),
                Vec3::new(2.5981, -3.0, 1.5),
                vec![vbox((0, 17), (-1.0, 0.0, -3.0), (2.0, 8.0, 2.0))],
            ),
            Vec3::new(-2.7489, -1.0472, 3.1416),
        ),
        rotated(
            vpart(
                "rod_2",
                Some(1),
                Vec3::new(-2.5981, -3.0, 1.5),
                vec![vbox((0, 17), (-1.0, 0.0, -3.0), (2.0, 8.0, 2.0))],
            ),
            Vec3::new(-2.7489, 1.0472, 3.1416),
        ),
        rotated(
            vpart(
                "rod_3",
                Some(1),
                Vec3::new(0.0, -3.0, -3.0),
                vec![vbox((0, 17), (-1.0, 0.0, -3.0), (2.0, 8.0, 2.0))],
            ),
            Vec3::new(0.3927, 0.0, 0.0),
        ),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, 4.0, 0.0),
            vec![
                vbox((4, 24), (-5.0, -5.0, -4.2), (10.0, 3.0, 4.0)),
                vbox((0, 0), (-4.0, -8.0, -4.0), (8.0, 8.0, 8.0)),
            ],
        ),
        vpart(
            "eyes",
            Some(5),
            Vec3::new(0.0, 0.0, 0.0),
            vec![
                vbox((4, 24), (-5.0, -5.0, -4.2), (10.0, 3.0, 4.0)),
                vbox((0, 0), (-4.0, -8.0, -4.0), (8.0, 8.0, 8.0)),
            ],
        ),
        vpart("wind_body", None, Vec3::new(0.0, 0.0, 0.0), vec![]),
        vpart("wind_bottom", Some(7), Vec3::new(0.0, 24.0, 0.0), vec![]),
        vpart("wind_mid", Some(8), Vec3::new(0.0, -7.0, 0.0), vec![]),
        vpart("wind_top", Some(9), Vec3::new(0.0, -6.0, 0.0), vec![]),
    ];
    bake_model(parts, 32, 32)
}

/// Vanilla `BreezeModel.createWindLayer`.
pub fn bake_breeze_wind_model() -> BakedEntityModel {
    let parts = vec![
        vpart("body", None, Vec3::new(0.0, 0.0, 0.0), vec![]),
        vpart("rods", Some(0), Vec3::new(0.0, 8.0, 0.0), vec![]),
        rotated(
            vpart("rod_1", Some(1), Vec3::new(2.5981, -3.0, 1.5), vec![]),
            Vec3::new(-2.7489, -1.0472, 3.1416),
        ),
        rotated(
            vpart("rod_2", Some(1), Vec3::new(-2.5981, -3.0, 1.5), vec![]),
            Vec3::new(-2.7489, 1.0472, 3.1416),
        ),
        rotated(
            vpart("rod_3", Some(1), Vec3::new(0.0, -3.0, -3.0), vec![]),
            Vec3::new(0.3927, 0.0, 0.0),
        ),
        vpart("head", Some(0), Vec3::new(0.0, 4.0, 0.0), vec![]),
        vpart("eyes", Some(5), Vec3::new(0.0, 0.0, 0.0), vec![]),
        vpart("wind_body", None, Vec3::new(0.0, 0.0, 0.0), vec![]),
        vpart(
            "wind_bottom",
            Some(7),
            Vec3::new(0.0, 24.0, 0.0),
            vec![vbox((1, 83), (-2.5, -7.0, -2.5), (5.0, 7.0, 5.0))],
        ),
        vpart(
            "wind_mid",
            Some(8),
            Vec3::new(0.0, -7.0, 0.0),
            vec![
                vbox((74, 28), (-6.0, -6.0, -6.0), (12.0, 6.0, 12.0)),
                vbox((78, 32), (-4.0, -6.0, -4.0), (8.0, 6.0, 8.0)),
                vbox((49, 71), (-2.5, -6.0, -2.5), (5.0, 6.0, 5.0)),
            ],
        ),
        vpart(
            "wind_top",
            Some(9),
            Vec3::new(0.0, -6.0, 0.0),
            vec![
                vbox((0, 0), (-9.0, -8.0, -9.0), (18.0, 8.0, 18.0)),
                vbox((6, 6), (-6.0, -8.0, -6.0), (12.0, 8.0, 12.0)),
                vbox((105, 57), (-2.5, -8.0, -2.5), (5.0, 8.0, 5.0)),
            ],
        ),
    ];
    bake_model(parts, 128, 128)
}

/// Vanilla `BreezeModel.createEyesLayer`.
pub fn bake_breeze_eyes_model() -> BakedEntityModel {
    let parts = vec![
        vpart("body", None, Vec3::new(0.0, 0.0, 0.0), vec![]),
        vpart("rods", Some(0), Vec3::new(0.0, 8.0, 0.0), vec![]),
        rotated(
            vpart("rod_1", Some(1), Vec3::new(2.5981, -3.0, 1.5), vec![]),
            Vec3::new(-2.7489, -1.0472, 3.1416),
        ),
        rotated(
            vpart("rod_2", Some(1), Vec3::new(-2.5981, -3.0, 1.5), vec![]),
            Vec3::new(-2.7489, 1.0472, 3.1416),
        ),
        rotated(
            vpart("rod_3", Some(1), Vec3::new(0.0, -3.0, -3.0), vec![]),
            Vec3::new(0.3927, 0.0, 0.0),
        ),
        vpart("head", Some(0), Vec3::new(0.0, 4.0, 0.0), vec![]),
        vpart(
            "eyes",
            Some(5),
            Vec3::new(0.0, 0.0, 0.0),
            vec![
                vbox((4, 24), (-5.0, -5.0, -4.2), (10.0, 3.0, 4.0)),
                vbox((0, 0), (-4.0, -8.0, -4.0), (8.0, 8.0, 8.0)),
            ],
        ),
        vpart("wind_body", None, Vec3::new(0.0, 0.0, 0.0), vec![]),
        vpart("wind_bottom", Some(7), Vec3::new(0.0, 24.0, 0.0), vec![]),
        vpart("wind_mid", Some(8), Vec3::new(0.0, -7.0, 0.0), vec![]),
        vpart("wind_top", Some(9), Vec3::new(0.0, -6.0, 0.0), vec![]),
    ];
    bake_model(parts, 32, 32)
}

/// Vanilla `AdultCamelModel.createBodyLayer`.
pub fn bake_camel_model() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 4.0, 9.5),
            vec![vbox((0, 25), (-7.5, -12.0, -23.5), (15.0, 12.0, 27.0))],
        ),
        vpart(
            "hump",
            Some(0),
            Vec3::new(0.0, -12.0, -10.0),
            vec![vbox((74, 0), (-4.5, -5.0, -5.5), (9.0, 5.0, 11.0))],
        ),
        vpart(
            "tail",
            Some(0),
            Vec3::new(0.0, -9.0, 3.5),
            vec![vbox((122, 0), (-1.5, 0.0, 0.0), (3.0, 14.0, 0.0))],
        ),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, -3.0, -19.5),
            vec![
                vbox((60, 24), (-3.5, -7.0, -15.0), (7.0, 8.0, 19.0)),
                vbox((21, 0), (-3.5, -21.0, -15.0), (7.0, 14.0, 7.0)),
                vbox((50, 0), (-2.5, -21.0, -21.0), (5.0, 5.0, 6.0)),
            ],
        ),
        vpart(
            "left_ear",
            Some(3),
            Vec3::new(2.5, -21.0, -9.5),
            vec![vbox((45, 0), (-0.5, 0.5, -1.0), (3.0, 1.0, 2.0))],
        ),
        vpart(
            "right_ear",
            Some(3),
            Vec3::new(-2.5, -21.0, -9.5),
            vec![vbox((67, 0), (-2.5, 0.5, -1.0), (3.0, 1.0, 2.0))],
        ),
        vpart(
            "left_hind_leg",
            None,
            Vec3::new(4.9, 1.0, 9.5),
            vec![vbox((58, 16), (-2.5, 2.0, -2.5), (5.0, 21.0, 5.0))],
        ),
        vpart(
            "right_hind_leg",
            None,
            Vec3::new(-4.9, 1.0, 9.5),
            vec![vbox((94, 16), (-2.5, 2.0, -2.5), (5.0, 21.0, 5.0))],
        ),
        vpart(
            "left_front_leg",
            None,
            Vec3::new(4.9, 1.0, -10.5),
            vec![vbox((0, 0), (-2.5, 2.0, -2.5), (5.0, 21.0, 5.0))],
        ),
        vpart(
            "right_front_leg",
            None,
            Vec3::new(-4.9, 1.0, -10.5),
            vec![vbox((0, 26), (-2.5, 2.0, -2.5), (5.0, 21.0, 5.0))],
        ),
    ];
    bake_model(parts, 128, 128)
}

/// Vanilla `BabyCamelModel.createBodyLayer`.
pub fn bake_baby_camel_model() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 7.0, 0.0),
            vec![vbox((0, 14), (-4.5, -4.0, -8.0), (9.0, 8.0, 16.0))],
        ),
        vpart(
            "tail",
            Some(0),
            Vec3::new(0.0, -1.5, 8.05),
            vec![vbox((50, 38), (-1.5, -0.5, 0.0), (3.0, 9.0, 0.0))],
        ),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, 1.0, -7.5),
            vec![
                vbox((20, 0), (-2.5, -3.0, -7.5), (5.0, 5.0, 7.0)),
                vbox((0, 0), (-2.5, -12.0, -7.5), (5.0, 9.0, 5.0)),
                vbox((0, 14), (-2.5, -12.0, -10.5), (5.0, 4.0, 3.0)),
            ],
        ),
        vpart(
            "right_ear",
            Some(2),
            Vec3::new(-2.5, -11.0, -4.0),
            vec![vbox((37, 0), (-3.0, -0.5, -1.0), (3.0, 1.0, 2.0))],
        ),
        vpart(
            "left_ear",
            Some(2),
            Vec3::new(2.5, -11.0, -4.0),
            vec![vbox((47, 0), (0.0, -0.5, -1.0), (3.0, 1.0, 2.0))],
        ),
        vpart(
            "right_front_leg",
            None,
            Vec3::new(-3.0, 11.5, -5.5),
            vec![vbox((36, 14), (-1.5, -0.5, -1.5), (3.0, 13.0, 3.0))],
        ),
        vpart(
            "left_front_leg",
            None,
            Vec3::new(3.0, 11.5, -5.5),
            vec![vbox((48, 14), (-1.5, -0.5, -1.5), (3.0, 13.0, 3.0))],
        ),
        vpart(
            "left_hind_leg",
            None,
            Vec3::new(3.0, 11.5, 5.5),
            vec![vbox((12, 38), (-1.5, -0.5, -1.5), (3.0, 13.0, 3.0))],
        ),
        vpart(
            "right_hind_leg",
            None,
            Vec3::new(-3.0, 11.5, 5.5),
            vec![vbox((0, 38), (-1.5, -0.5, -1.5), (3.0, 13.0, 3.0))],
        ),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `CamelSaddleModel.createSaddleLayer`.
///
/// `CamelSaddleModel.setupAnim` shows the reins only while ridden.
pub fn bake_camel_saddle_model(ridden: bool) -> BakedEntityModel {
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 4.0, 9.5),
            vec![vbox((0, 25), (-7.5, -12.0, -23.5), (15.0, 12.0, 27.0))],
        ),
        vpart(
            "hump",
            Some(0),
            Vec3::new(0.0, -12.0, -10.0),
            vec![vbox((74, 0), (-4.5, -5.0, -5.5), (9.0, 5.0, 11.0))],
        ),
        vpart(
            "tail",
            Some(0),
            Vec3::new(0.0, -9.0, 3.5),
            vec![vbox((122, 0), (-1.5, 0.0, 0.0), (3.0, 14.0, 0.0))],
        ),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, -3.0, -19.5),
            vec![
                vbox((60, 24), (-3.5, -7.0, -15.0), (7.0, 8.0, 19.0)),
                vbox((21, 0), (-3.5, -21.0, -15.0), (7.0, 14.0, 7.0)),
                vbox((50, 0), (-2.5, -21.0, -21.0), (5.0, 5.0, 6.0)),
            ],
        ),
        vpart(
            "left_ear",
            Some(3),
            Vec3::new(2.5, -21.0, -9.5),
            vec![vbox((45, 0), (-0.5, 0.5, -1.0), (3.0, 1.0, 2.0))],
        ),
        vpart(
            "right_ear",
            Some(3),
            Vec3::new(-2.5, -21.0, -9.5),
            vec![vbox((67, 0), (-2.5, 0.5, -1.0), (3.0, 1.0, 2.0))],
        ),
        vpart(
            "reins",
            Some(3),
            Vec3::new(0.0, 0.0, 0.0),
            if ridden {
                vec![
                    vbox((98, 42), (3.51, -18.0, -17.0), (0.0, 7.0, 15.0)),
                    vbox((84, 57), (-3.5, -18.0, -2.0), (7.0, 7.0, 0.0)),
                    vbox((98, 42), (-3.51, -18.0, -17.0), (0.0, 7.0, 15.0)),
                ]
            } else {
                vec![]
            },
        ),
        vpart(
            "bridle",
            Some(3),
            Vec3::new(0.0, 0.0, 0.0),
            vec![
                deformed(vbox((60, 87), (-3.5, -7.0, -15.0), (7.0, 8.0, 19.0)), 0.05),
                deformed(vbox((21, 64), (-3.5, -21.0, -15.0), (7.0, 14.0, 7.0)), 0.05),
                deformed(vbox((50, 64), (-2.5, -21.0, -21.0), (5.0, 5.0, 6.0)), 0.05),
                vbox((74, 70), (2.5, -19.0, -18.0), (1.0, 2.0, 2.0)),
                mirrored(vbox((74, 70), (-3.5, -19.0, -18.0), (1.0, 2.0, 2.0))),
            ],
        ),
        vpart(
            "saddle",
            Some(0),
            Vec3::new(0.0, 0.0, 0.0),
            vec![
                deformed(vbox((74, 64), (-4.5, -17.0, -15.5), (9.0, 5.0, 11.0)), 0.05),
                deformed(
                    vbox((92, 114), (-3.5, -20.0, -15.5), (7.0, 3.0, 11.0)),
                    0.05,
                ),
                deformed(
                    vbox((0, 89), (-7.5, -12.0, -23.5), (15.0, 12.0, 27.0)),
                    0.05,
                ),
            ],
        ),
        vpart(
            "left_hind_leg",
            None,
            Vec3::new(4.9, 1.0, 9.5),
            vec![vbox((58, 16), (-2.5, 2.0, -2.5), (5.0, 21.0, 5.0))],
        ),
        vpart(
            "right_hind_leg",
            None,
            Vec3::new(-4.9, 1.0, 9.5),
            vec![vbox((94, 16), (-2.5, 2.0, -2.5), (5.0, 21.0, 5.0))],
        ),
        vpart(
            "left_front_leg",
            None,
            Vec3::new(4.9, 1.0, -10.5),
            vec![vbox((0, 0), (-2.5, 2.0, -2.5), (5.0, 21.0, 5.0))],
        ),
        vpart(
            "right_front_leg",
            None,
            Vec3::new(-4.9, 1.0, -10.5),
            vec![vbox((0, 26), (-2.5, 2.0, -2.5), (5.0, 21.0, 5.0))],
        ),
    ];
    bake_model(parts, 128, 128)
}

/// Vanilla `FrogModel.createBodyLayer`.
pub fn bake_frog_model() -> BakedEntityModel {
    let parts = vec![
        vpart("root", None, Vec3::new(0.0, 24.0, 0.0), vec![]),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, -2.0, 4.0),
            vec![
                vbox((3, 1), (-3.5, -2.0, -8.0), (7.0, 3.0, 9.0)),
                vbox((23, 22), (-3.5, -1.0, -8.0), (7.0, 0.0, 9.0)),
            ],
        ),
        vpart(
            "head",
            Some(1),
            Vec3::new(0.0, -2.0, -1.0),
            vec![
                vbox((23, 13), (-3.5, -1.0, -7.0), (7.0, 0.0, 9.0)),
                vbox((0, 13), (-3.5, -2.0, -7.0), (7.0, 3.0, 9.0)),
            ],
        ),
        vpart("eyes", Some(2), Vec3::new(-0.5, 0.0, 2.0), vec![]),
        vpart(
            "right_eye",
            Some(3),
            Vec3::new(-1.5, -3.0, -6.5),
            vec![vbox((0, 0), (-1.5, -1.0, -1.5), (3.0, 2.0, 3.0))],
        ),
        vpart(
            "left_eye",
            Some(3),
            Vec3::new(2.5, -3.0, -6.5),
            vec![vbox((0, 5), (-1.5, -1.0, -1.5), (3.0, 2.0, 3.0))],
        ),
        vpart(
            "croaking_body",
            Some(1),
            Vec3::new(0.0, -1.0, -5.0),
            vec![deformed(
                vbox((26, 5), (-3.5, -0.1, -2.9), (7.0, 2.0, 3.0)),
                -0.1,
            )],
        ),
        vpart(
            "tongue",
            Some(1),
            Vec3::new(0.0, -1.01, 1.0),
            vec![vbox((17, 13), (-2.0, 0.0, -7.1), (4.0, 0.0, 7.0))],
        ),
        vpart(
            "left_arm",
            Some(1),
            Vec3::new(4.0, -1.0, -6.5),
            vec![vbox((0, 32), (-1.0, 0.0, -1.0), (2.0, 3.0, 3.0))],
        ),
        vpart(
            "left_hand",
            Some(8),
            Vec3::new(0.0, 3.0, -1.0),
            vec![vbox((18, 40), (-4.0, 0.01, -4.0), (8.0, 0.0, 8.0))],
        ),
        vpart(
            "right_arm",
            Some(1),
            Vec3::new(-4.0, -1.0, -6.5),
            vec![vbox((0, 38), (-1.0, 0.0, -1.0), (2.0, 3.0, 3.0))],
        ),
        vpart(
            "right_hand",
            Some(10),
            Vec3::new(0.0, 3.0, 0.0),
            vec![vbox((2, 40), (-4.0, 0.01, -5.0), (8.0, 0.0, 8.0))],
        ),
        vpart(
            "left_leg",
            Some(0),
            Vec3::new(3.5, -3.0, 4.0),
            vec![vbox((14, 25), (-1.0, 0.0, -2.0), (3.0, 3.0, 4.0))],
        ),
        vpart(
            "left_foot",
            Some(12),
            Vec3::new(2.0, 3.0, 0.0),
            vec![vbox((2, 32), (-4.0, 0.01, -4.0), (8.0, 0.0, 8.0))],
        ),
        vpart(
            "right_leg",
            Some(0),
            Vec3::new(-3.5, -3.0, 4.0),
            vec![vbox((0, 25), (-2.0, 0.0, -2.0), (3.0, 3.0, 4.0))],
        ),
        vpart(
            "right_foot",
            Some(14),
            Vec3::new(-2.0, 3.0, 0.0),
            vec![vbox((18, 32), (-4.0, 0.01, -4.0), (8.0, 0.0, 8.0))],
        ),
    ];
    bake_model(parts, 48, 48)
}

/// Vanilla `RavagerModel.createBodyLayer`.
pub fn bake_ravager_model() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "neck",
            None,
            Vec3::new(0.0, -7.0, 5.5),
            vec![vbox((68, 73), (-5.0, -1.0, -18.0), (10.0, 10.0, 18.0))],
        ),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, 16.0, -17.0),
            vec![
                vbox((0, 0), (-8.0, -20.0, -14.0), (16.0, 20.0, 16.0)),
                vbox((0, 0), (-2.0, -6.0, -18.0), (4.0, 8.0, 4.0)),
            ],
        ),
        rotated(
            vpart(
                "right_horn",
                Some(1),
                Vec3::new(-10.0, -14.0, -8.0),
                vec![vbox((74, 55), (0.0, -14.0, -2.0), (2.0, 14.0, 4.0))],
            ),
            Vec3::new(1.0995574, 0.0, 0.0),
        ),
        rotated(
            vpart(
                "left_horn",
                Some(1),
                Vec3::new(8.0, -14.0, -8.0),
                vec![mirrored(vbox(
                    (74, 55),
                    (0.0, -14.0, -2.0),
                    (2.0, 14.0, 4.0),
                ))],
            ),
            Vec3::new(1.0995574, 0.0, 0.0),
        ),
        vpart(
            "mouth",
            Some(1),
            Vec3::new(0.0, -2.0, 2.0),
            vec![vbox((0, 36), (-8.0, 0.0, -16.0), (16.0, 3.0, 16.0))],
        ),
        rotated(
            vpart(
                "body",
                None,
                Vec3::new(0.0, 1.0, 2.0),
                vec![
                    vbox((0, 55), (-7.0, -10.0, -7.0), (14.0, 16.0, 20.0)),
                    vbox((0, 91), (-6.0, 6.0, -7.0), (12.0, 13.0, 18.0)),
                ],
            ),
            Vec3::new(1.5707964, 0.0, 0.0),
        ),
        vpart(
            "right_hind_leg",
            None,
            Vec3::new(-8.0, -13.0, 18.0),
            vec![vbox((96, 0), (-4.0, 0.0, -4.0), (8.0, 37.0, 8.0))],
        ),
        vpart(
            "left_hind_leg",
            None,
            Vec3::new(8.0, -13.0, 18.0),
            vec![mirrored(vbox((96, 0), (-4.0, 0.0, -4.0), (8.0, 37.0, 8.0)))],
        ),
        vpart(
            "right_front_leg",
            None,
            Vec3::new(-8.0, -13.0, -5.0),
            vec![vbox((64, 0), (-4.0, 0.0, -4.0), (8.0, 37.0, 8.0))],
        ),
        vpart(
            "left_front_leg",
            None,
            Vec3::new(8.0, -13.0, -5.0),
            vec![mirrored(vbox((64, 0), (-4.0, 0.0, -4.0), (8.0, 37.0, 8.0)))],
        ),
    ];
    bake_model(parts, 128, 128)
}

/// Vanilla `VexModel.createBodyLayer`.
pub fn bake_vex_model() -> BakedEntityModel {
    let parts = vec![
        vpart("root", None, Vec3::new(0.0, -2.5, 0.0), vec![]),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, 20.0, 0.0),
            vec![vbox((0, 0), (-2.5, -5.0, -2.5), (5.0, 5.0, 5.0))],
        ),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, 20.0, 0.0),
            vec![
                vbox((0, 10), (-1.5, 0.0, -1.0), (3.0, 4.0, 2.0)),
                deformed(vbox((0, 16), (-1.5, 1.0, -1.0), (3.0, 5.0, 2.0)), -0.2),
            ],
        ),
        vpart(
            "right_arm",
            Some(2),
            Vec3::new(-1.75, 0.25, 0.0),
            vec![deformed(
                vbox((23, 0), (-1.25, -0.5, -1.0), (2.0, 4.0, 2.0)),
                -0.1,
            )],
        ),
        vpart(
            "left_arm",
            Some(2),
            Vec3::new(1.75, 0.25, 0.0),
            vec![deformed(
                vbox((23, 6), (-0.75, -0.5, -1.0), (2.0, 4.0, 2.0)),
                -0.1,
            )],
        ),
        vpart(
            "left_wing",
            Some(2),
            Vec3::new(0.5, 1.0, 1.0),
            vec![mirrored(vbox((16, 14), (0.0, 0.0, 0.0), (0.0, 5.0, 8.0)))],
        ),
        vpart(
            "right_wing",
            Some(2),
            Vec3::new(-0.5, 1.0, 1.0),
            vec![vbox((16, 14), (0.0, 0.0, 0.0), (0.0, 5.0, 8.0))],
        ),
    ];
    bake_model(parts, 32, 32)
}

/// Vanilla `NautilusModel.createBodyLayer`.
pub fn bake_nautilus_model() -> BakedEntityModel {
    let parts = vec![
        vpart("root", None, Vec3::new(0.0, 29.0, -6.0), vec![]),
        vpart(
            "shell",
            Some(0),
            Vec3::new(0.0, -13.0, 5.0),
            vec![
                vbox((0, 0), (-7.0, -10.0, -7.0), (14.0, 10.0, 16.0)),
                vbox((0, 26), (-7.0, 0.0, -7.0), (14.0, 8.0, 20.0)),
                vbox((48, 26), (-7.0, 0.0, 6.0), (14.0, 8.0, 0.0)),
            ],
        ),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, -8.5, 12.3),
            vec![
                vbox((0, 54), (-5.0, -4.51, -3.0), (10.0, 8.0, 14.0)),
                vbox((0, 76), (-5.0, -4.51, 7.0), (10.0, 8.0, 0.0)),
            ],
        ),
        vpart(
            "upper_mouth",
            Some(2),
            Vec3::new(0.0, -2.51, 7.0),
            vec![deformed(
                vbox((54, 54), (-5.0, -2.0, 0.0), (10.0, 4.0, 4.0)),
                -0.001,
            )],
        ),
        vpart(
            "inner_mouth",
            Some(2),
            Vec3::new(0.0, -0.51, 7.5),
            vec![vbox((54, 70), (-3.0, -2.0, -0.5), (6.0, 4.0, 4.0))],
        ),
        vpart(
            "lower_mouth",
            Some(2),
            Vec3::new(0.0, 1.49, 7.0),
            vec![deformed(
                vbox((54, 62), (-5.0, -1.98, 0.0), (10.0, 4.0, 4.0)),
                -0.001,
            )],
        ),
    ];
    bake_model(parts, 128, 128)
}

/// Vanilla `NautilusModel.createBabyBodyLayer`.
pub fn bake_baby_nautilus_model() -> BakedEntityModel {
    let parts = vec![
        vpart("root", None, Vec3::new(-0.5, 28.0, -0.5), vec![]),
        vpart(
            "shell",
            Some(0),
            Vec3::new(3.0, -8.0, -2.0),
            vec![
                vbox((0, 0), (-6.0, -4.0, -1.0), (7.0, 4.0, 7.0)),
                vbox((0, 11), (-6.0, 0.0, -1.0), (7.0, 4.0, 9.0)),
                vbox((23, 11), (-6.0, 0.0, 5.0), (7.0, 4.0, 0.0)),
            ],
        ),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.5, -5.0, 3.0),
            vec![
                vbox((0, 24), (-2.5, -3.01, -1.0), (5.0, 4.0, 7.0)),
                vbox((0, 35), (-2.5, -3.01, 4.1), (5.0, 4.0, 0.0)),
            ],
        ),
        vpart(
            "upper_mouth",
            Some(2),
            Vec3::new(0.0, -2.01, 3.9),
            vec![deformed(
                vbox((24, 24), (-2.5, -1.0, 0.0), (5.0, 2.0, 2.0)),
                -0.001,
            )],
        ),
        vpart(
            "inner_mouth",
            Some(2),
            Vec3::new(0.0, -1.01, 4.9),
            vec![vbox((24, 32), (-1.5, -1.0, -1.0), (3.0, 2.0, 2.0))],
        ),
        vpart(
            "lower_mouth",
            Some(2),
            Vec3::new(0.0, -0.01, 3.9),
            vec![deformed(
                vbox((24, 28), (-2.5, -1.0, 0.0), (5.0, 2.0, 2.0)),
                -0.001,
            )],
        ),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `NautilusArmorModel.createBodyLayer`.
pub fn bake_nautilus_armor_model() -> BakedEntityModel {
    let parts = vec![
        vpart("root", None, Vec3::new(0.0, 29.0, -6.0), vec![]),
        vpart(
            "shell",
            Some(0),
            Vec3::new(0.0, -13.0, 5.0),
            vec![
                deformed(vbox((0, 0), (-7.0, -10.0, -7.0), (14.0, 10.0, 16.0)), 0.01),
                deformed(vbox((0, 26), (-7.0, 0.0, -7.0), (14.0, 8.0, 20.0)), 0.01),
                vbox((48, 26), (-7.0, 0.0, 6.0), (14.0, 8.0, 0.0)),
            ],
        ),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, -8.5, 12.3),
            vec![
                vbox((0, 54), (-5.0, -4.51, -3.0), (10.0, 8.0, 14.0)),
                vbox((0, 76), (-5.0, -4.51, 7.0), (10.0, 8.0, 0.0)),
            ],
        ),
        vpart(
            "upper_mouth",
            Some(2),
            Vec3::new(0.0, -2.51, 7.0),
            vec![deformed(
                vbox((54, 54), (-5.0, -2.0, 0.0), (10.0, 4.0, 4.0)),
                -0.001,
            )],
        ),
        vpart(
            "inner_mouth",
            Some(2),
            Vec3::new(0.0, -0.51, 7.5),
            vec![vbox((54, 70), (-3.0, -2.0, -0.5), (6.0, 4.0, 4.0))],
        ),
        vpart(
            "lower_mouth",
            Some(2),
            Vec3::new(0.0, 1.49, 7.0),
            vec![deformed(
                vbox((54, 62), (-5.0, -1.98, 0.0), (10.0, 4.0, 4.0)),
                -0.001,
            )],
        ),
    ];
    bake_model(parts, 128, 128)
}

/// Vanilla `NautilusSaddleModel.createSaddleLayer`.
pub fn bake_nautilus_saddle_model() -> BakedEntityModel {
    let parts = vec![
        vpart("root", None, Vec3::new(0.0, 29.0, -6.0), vec![]),
        vpart(
            "shell",
            Some(0),
            Vec3::new(0.0, -13.0, 5.0),
            vec![deformed(
                vbox((0, 0), (-7.0, -10.0, -7.0), (14.0, 10.0, 16.0)),
                0.2,
            )],
        ),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, -8.5, 12.3),
            vec![
                vbox((0, 54), (-5.0, -4.51, -3.0), (10.0, 8.0, 14.0)),
                vbox((0, 76), (-5.0, -4.51, 7.0), (10.0, 8.0, 0.0)),
            ],
        ),
        vpart(
            "upper_mouth",
            Some(2),
            Vec3::new(0.0, -2.51, 7.0),
            vec![deformed(
                vbox((54, 54), (-5.0, -2.0, 0.0), (10.0, 4.0, 4.0)),
                -0.001,
            )],
        ),
        vpart(
            "inner_mouth",
            Some(2),
            Vec3::new(0.0, -0.51, 7.5),
            vec![vbox((54, 70), (-3.0, -2.0, -0.5), (6.0, 4.0, 4.0))],
        ),
        vpart(
            "lower_mouth",
            Some(2),
            Vec3::new(0.0, 1.49, 7.0),
            vec![deformed(
                vbox((54, 62), (-5.0, -1.98, 0.0), (10.0, 4.0, 4.0)),
                -0.001,
            )],
        ),
    ];
    bake_model(parts, 128, 128)
}

/// Vanilla `ZombieNautilusCoralModel.createBodyLayer`.
pub fn bake_zombie_nautilus_coral_model() -> BakedEntityModel {
    let parts = vec![
        vpart("root", None, Vec3::new(0.0, 29.0, -6.0), vec![]),
        vpart(
            "shell",
            Some(0),
            Vec3::new(0.0, -13.0, 5.0),
            vec![
                vbox((0, 0), (-7.0, -10.0, -7.0), (14.0, 10.0, 16.0)),
                vbox((0, 26), (-7.0, 0.0, -7.0), (14.0, 8.0, 20.0)),
                vbox((48, 26), (-7.0, 0.0, 6.0), (14.0, 8.0, 0.0)),
            ],
        ),
        vpart("corals", Some(1), Vec3::new(8.0, 4.5, -8.0), vec![]),
        vpart("yellow_coral", Some(2), Vec3::new(0.0, -11.0, 11.0), vec![]),
        rotated(
            vpart(
                "yellow_coral_second",
                Some(3),
                Vec3::new(0.0, 0.0, 2.0),
                vec![vbox((0, 85), (-4.5, -3.5, 0.0), (6.0, 8.0, 0.0))],
            ),
            Vec3::new(0.0, -0.7854, 0.0),
        ),
        rotated(
            vpart(
                "yellow_coral_first",
                Some(3),
                Vec3::new(0.0, 0.0, 0.0),
                vec![vbox((0, 85), (-4.5, -3.5, 0.0), (6.0, 8.0, 0.0))],
            ),
            Vec3::new(0.0, 0.7854, 0.0),
        ),
        vpart(
            "pink_coral",
            Some(2),
            Vec3::new(-12.5, -18.0, 11.0),
            vec![vbox((-8, 94), (-4.5, 4.5, 0.0), (6.0, 0.0, 8.0))],
        ),
        rotated(
            vpart(
                "pink_coral_second",
                Some(6),
                Vec3::new(-1.5, 4.5, 4.0),
                vec![vbox((-8, 94), (-3.0, 0.0, -4.0), (6.0, 0.0, 8.0))],
            ),
            Vec3::new(0.0, 0.0, 1.5708),
        ),
        vpart("blue_coral", Some(2), Vec3::new(-14.0, 0.0, 5.5), vec![]),
        rotated(
            vpart(
                "blue_second",
                Some(8),
                Vec3::new(0.0, 0.0, -2.0),
                vec![vbox((0, 102), (-3.5, -5.5, 0.0), (5.0, 10.0, 0.0))],
            ),
            Vec3::new(0.0, 0.7854, 0.0),
        ),
        rotated(
            vpart(
                "blue_first",
                Some(8),
                Vec3::new(0.0, 0.0, 0.0),
                vec![vbox((0, 102), (-3.5, -5.5, 0.0), (5.0, 10.0, 0.0))],
            ),
            Vec3::new(0.0, -0.7854, 0.0),
        ),
        vpart("red_coral", Some(2), Vec3::new(0.0, 0.0, 0.0), vec![]),
        rotated(
            vpart(
                "red_coral_second",
                Some(11),
                Vec3::new(-0.5, -1.0, 1.5),
                vec![vbox((0, 112), (-2.5, -5.5, 0.0), (4.0, 10.0, 0.0))],
            ),
            Vec3::new(0.0, -0.829, 0.0),
        ),
        rotated(
            vpart(
                "red_coral_first",
                Some(11),
                Vec3::new(0.0, 0.0, 0.0),
                vec![vbox((0, 112), (-4.5, -5.5, 0.0), (6.0, 10.0, 0.0))],
            ),
            Vec3::new(0.0, 0.7854, 0.0),
        ),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, -8.5, 12.3),
            vec![
                vbox((0, 54), (-5.0, -4.51, -3.0), (10.0, 8.0, 14.0)),
                vbox((0, 76), (-5.0, -4.51, 7.0), (10.0, 8.0, 0.0)),
            ],
        ),
        vpart(
            "upper_mouth",
            Some(14),
            Vec3::new(0.0, -2.51, 7.0),
            vec![deformed(
                vbox((54, 54), (-5.0, -2.0, 0.0), (10.0, 4.0, 4.0)),
                -0.001,
            )],
        ),
        vpart(
            "inner_mouth",
            Some(14),
            Vec3::new(0.0, -0.51, 7.5),
            vec![vbox((54, 70), (-3.0, -2.0, -0.5), (6.0, 4.0, 4.0))],
        ),
        vpart(
            "lower_mouth",
            Some(14),
            Vec3::new(0.0, 1.49, 7.0),
            vec![deformed(
                vbox((54, 62), (-5.0, -1.98, 0.0), (10.0, 4.0, 4.0)),
                -0.001,
            )],
        ),
    ];
    bake_model(parts, 128, 128)
}

/// Vanilla `CamelModel.setupAnim`: the head looks (clamped), the walk runs
/// off the walk animation, and a sitting camel holds `CAMEL_SIT_POSE`.
// TODO: the sit, stand-up, dash and idle animation states (`Camel`'s
// `setupAnimationStates`, which time them off the pose change tick).
#[allow(clippy::too_many_arguments)]
pub fn compute_camel_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    is_baby: bool,
    sitting: bool,
    age_secs: f32,
) -> PartAnim {
    let mut d = KfDeltas::new(model);
    if let Some(head) = find_part(&model.parts, "head") {
        d.set_rot(
            model,
            head,
            head_rotation(
                head_x_rot_deg.clamp(-25.0, 45.0),
                local_head_y_rot_deg.clamp(-30.0, 30.0),
            ),
        );
    }
    let name = |anim: &str| {
        if is_baby {
            format!("camel_baby_{anim}")
        } else {
            format!("camel_{anim}")
        }
    };
    if sitting {
        apply_kf_scaled(kf_table(&name("sit_pose")), model, age_secs, 1.0, &mut d);
    } else {
        apply_kf_walk(
            kf_table(&name("walk")),
            model,
            walk_pos,
            walk_speed,
            2.0,
            2.5,
            &mut d,
        );
    }
    d.emit(model)
}

/// Vanilla `FrogModel.setupAnim`: walking on land, swimming in water, the
/// water idle while still in it; the croaking sac only shows mid-croak.
// TODO: the jump, croak and tongue animation states.
pub fn compute_frog_anim(
    model: &BakedEntityModel,
    walk_pos: f32,
    walk_speed: f32,
    in_water: bool,
    age_secs: f32,
) -> PartAnim {
    let mut d = KfDeltas::new(model);
    if in_water {
        apply_kf_walk(
            kf_table("frog_swim"),
            model,
            walk_pos,
            walk_speed,
            1.0,
            2.5,
            &mut d,
        );
        // `Frog.tick`: `swimIdleAnimationState.animateWhen(isInWater &&
        // !walkAnimation.isMoving())`.
        if walk_speed <= 1.0e-5 {
            apply_kf_scaled(kf_table("frog_idle_water"), model, age_secs, 1.0, &mut d);
        }
    } else {
        apply_kf_walk(
            kf_table("frog_walk"),
            model,
            walk_pos,
            walk_speed,
            1.5,
            2.5,
            &mut d,
        );
    }
    let mut anim = d.emit(model);
    if let Some(sac) = find_part(&model.parts, "croaking_body") {
        anim.scale.push((sac, Vec3::ZERO));
    }
    anim
}

/// Vanilla `BreezeModel.setupAnim`: the idle runs whenever nothing else
/// does (`Breeze.tick` starts it if stopped).
// TODO: the shoot, slide, inhale and long-jump animation states.
pub fn compute_breeze_anim(model: &BakedEntityModel, age_secs: f32) -> PartAnim {
    let mut d = KfDeltas::new(model);
    apply_kf_scaled(kf_table("breeze_idle"), model, age_secs, 1.0, &mut d);
    d.emit(model)
}

/// Vanilla `NautilusModel.setupAnim`: the body turns a little toward where
/// it looks, and the swim runs on the walk animation plus a fifth of its
/// age, so it never quite stops.
pub fn compute_nautilus_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    age_ticks: f32,
) -> PartAnim {
    let mut d = KfDeltas::new(model);
    if let Some(body) = find_part(&model.parts, "body") {
        d.set_rot(
            model,
            body,
            head_rotation(
                head_x_rot_deg.clamp(-10.0, 10.0),
                local_head_y_rot_deg.clamp(-10.0, 10.0),
            ),
        );
    }
    apply_kf_walk(
        kf_table("nautilus_swimming"),
        model,
        walk_pos + age_ticks / 5.0,
        walk_speed + 0.2,
        2.0,
        3.0,
        &mut d,
    );
    d.emit(model)
}
