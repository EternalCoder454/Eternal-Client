//! Iron, snow and copper golems, allay and sulfur cube models.

#[allow(unused_imports)]
use super::*;

/// Vanilla `IronGolemModel.createBodyLayer`, 128x128.
pub fn bake_iron_golem_model() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "head",
            None,
            Vec3::new(0.0, -7.0, -2.0),
            vec![
                vbox((0, 0), (-4.0, -12.0, -5.5), (8.0, 10.0, 8.0)),
                vbox((24, 0), (-1.0, -5.0, -7.5), (2.0, 4.0, 2.0)),
            ],
        ),
        vpart(
            "body",
            None,
            Vec3::new(0.0, -7.0, 0.0),
            vec![
                vbox((0, 40), (-9.0, -2.0, -6.0), (18.0, 12.0, 11.0)),
                ModelCube {
                    deformation: 0.5,
                    ..vbox((0, 70), (-4.5, 10.0, -3.0), (9.0, 5.0, 6.0))
                },
            ],
        ),
        vpart(
            "right_arm",
            None,
            Vec3::new(0.0, -7.0, 0.0),
            vec![vbox((60, 21), (-13.0, -2.5, -3.0), (4.0, 30.0, 6.0))],
        ),
        vpart(
            "left_arm",
            None,
            Vec3::new(0.0, -7.0, 0.0),
            vec![vbox((60, 58), (9.0, -2.5, -3.0), (4.0, 30.0, 6.0))],
        ),
        vpart(
            "right_leg",
            None,
            Vec3::new(-4.0, 11.0, 0.0),
            vec![vbox((37, 0), (-3.5, -3.0, -3.0), (6.0, 16.0, 5.0))],
        ),
        // Vanilla's +5 (not +4) is deliberate.
        vpart(
            "left_leg",
            None,
            Vec3::new(5.0, 11.0, 0.0),
            vec![ModelCube {
                mirror: true,
                ..vbox((60, 0), (-3.5, -3.0, -3.0), (6.0, 16.0, 5.0))
            }],
        ),
    ];
    bake_model(parts, 128, 128)
}

/// Vanilla `AllayModel.createBodyLayer`.
pub fn bake_allay_model() -> BakedEntityModel {
    let arm = |u, v, x| deformed(vbox((u, v), (x, -0.5, -1.0), (1.0, 4.0, 2.0)), -0.01);
    let wing = vbox((16, 14), (0.0, 1.0, 0.0), (0.0, 5.0, 8.0));
    let parts = vec![
        vpart("root", None, Vec3::new(0.0, 23.5, 0.0), vec![]),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, -3.99, 0.0),
            vec![vbox((0, 0), (-2.5, -5.0, -2.5), (5.0, 5.0, 5.0))],
        ),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, -4.0, 0.0),
            vec![
                vbox((0, 10), (-1.5, 0.0, -1.0), (3.0, 4.0, 2.0)),
                deformed(vbox((0, 16), (-1.5, 0.0, -1.0), (3.0, 5.0, 2.0)), -0.2),
            ],
        ),
        vpart(
            "right_arm",
            Some(2),
            Vec3::new(-1.75, 0.5, 0.0),
            vec![arm(23, 0, -0.75)],
        ),
        vpart(
            "left_arm",
            Some(2),
            Vec3::new(1.75, 0.5, 0.0),
            vec![arm(23, 6, -0.25)],
        ),
        vpart("right_wing", Some(2), Vec3::new(-0.5, 0.0, 0.6), vec![wing]),
        vpart("left_wing", Some(2), Vec3::new(0.5, 0.0, 0.6), vec![wing]),
    ];
    bake_model(parts, 32, 32)
}

/// Vanilla `SnowGolemModel.createBodyLayer`.
pub fn bake_snow_golem_model() -> BakedEntityModel {
    let shrunk = |cube| deformed(cube, -0.5);
    let arm = || shrunk(vbox((32, 0), (-1.0, 0.0, -1.0), (12.0, 2.0, 2.0)));
    let parts = vec![
        vpart(
            "head",
            None,
            Vec3::new(0.0, 4.0, 0.0),
            vec![shrunk(vbox((0, 0), (-4.0, -8.0, -4.0), (8.0, 8.0, 8.0)))],
        ),
        rotated(
            vpart("left_arm", None, Vec3::new(5.0, 6.0, 1.0), vec![arm()]),
            Vec3::new(0.0, 0.0, 1.0),
        ),
        rotated(
            vpart("right_arm", None, Vec3::new(-5.0, 6.0, -1.0), vec![arm()]),
            Vec3::new(0.0, std::f32::consts::PI, -1.0),
        ),
        vpart(
            "upper_body",
            None,
            Vec3::new(0.0, 13.0, 0.0),
            vec![shrunk(vbox(
                (0, 16),
                (-5.0, -10.0, -5.0),
                (10.0, 10.0, 10.0),
            ))],
        ),
        vpart(
            "lower_body",
            None,
            Vec3::new(0.0, 24.0, 0.0),
            vec![shrunk(vbox(
                (0, 36),
                (-6.0, -12.0, -6.0),
                (12.0, 12.0, 12.0),
            ))],
        ),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `CopperGolemModel.createBodyLayer`. Its mesh is translated 24 down,
/// folded into the top-level offsets here.
pub fn bake_copper_golem_model() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 19.0, 0.0),
            vec![vbox((0, 15), (-4.0, -6.0, -3.0), (8.0, 6.0, 6.0))],
        ),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, -6.0, 0.0),
            vec![
                deformed(vbox((0, 0), (-4.0, -5.0, -5.0), (8.0, 5.0, 10.0)), 0.015),
                vbox((56, 0), (-1.0, -2.0, -6.0), (2.0, 3.0, 2.0)),
                deformed(vbox((37, 8), (-1.0, -9.0, -1.0), (2.0, 4.0, 2.0)), -0.015),
                deformed(vbox((37, 0), (-2.0, -13.0, -2.0), (4.0, 4.0, 4.0)), -0.015),
            ],
        ),
        vpart(
            "right_arm",
            Some(0),
            Vec3::new(-4.0, -6.0, 0.0),
            vec![vbox((36, 16), (-3.0, -1.0, -2.0), (3.0, 10.0, 4.0))],
        ),
        vpart(
            "left_arm",
            Some(0),
            Vec3::new(4.0, -6.0, 0.0),
            vec![vbox((50, 16), (0.0, -1.0, -2.0), (3.0, 10.0, 4.0))],
        ),
        vpart(
            "right_leg",
            None,
            Vec3::new(0.0, 19.0, 0.0),
            vec![vbox((0, 27), (-4.0, 0.0, -2.0), (4.0, 5.0, 4.0))],
        ),
        vpart(
            "left_leg",
            None,
            Vec3::new(0.0, 19.0, 0.0),
            vec![vbox((16, 27), (0.0, 0.0, -2.0), (4.0, 5.0, 4.0))],
        ),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `SulfurCubeModel` and `SmallSulfurCubeModel`: the translucent
/// outer cube or the inner one, centred on the model origin.
pub fn bake_sulfur_cube_model(small: bool, inner: bool) -> BakedEntityModel {
    let (tex, half, sheet) = match (small, inner) {
        (false, false) => ((0, 0), 9.0, 128),
        (false, true) => ((0, 36), 8.0, 128),
        (true, false) => ((0, 0), 5.0, 64),
        (true, true) => ((0, 20), 4.0, 64),
    };
    let parts = vec![vpart(
        "cube",
        None,
        Vec3::ZERO,
        vec![vbox(
            tex,
            (-half, -half, -half),
            (2.0 * half, 2.0 * half, 2.0 * half),
        )],
    )];
    bake_model(parts, sheet, sheet)
}
