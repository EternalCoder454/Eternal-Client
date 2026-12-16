//! Rabbit and sniffer models, adult and baby.

#[allow(unused_imports)]
use super::*;

/// Vanilla `AdultRabbitModel`, 64x64. `frontlegs`/`backlegs` and the hind-leg
/// parts are cubeless pivot containers; the haunches hang off the hind legs.
pub(super) fn rabbit_parts() -> Vec<EntityPart> {
    vec![
        EntityPart {
            default_rotation: Vec3::new(-std::f32::consts::FRAC_PI_8, 0.0, 0.0),
            ..vpart(
                "body",
                None,
                Vec3::new(0.0, 23.0, 4.0),
                vec![vbox((0, 0), (-4.0, -6.0, -9.0), (8.0, 6.0, 10.0))],
            )
        },
        vpart(
            "tail",
            Some(0),
            Vec3::new(0.0, -4.9916, 0.0125),
            vec![vbox((20, 16), (-2.0, -3.0084, -1.0125), (4.0, 4.0, 4.0))],
        ),
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_8, 0.0, 0.0),
            ..vpart(
                "head",
                Some(0),
                Vec3::new(0.0, -5.2929, -8.1213),
                vec![vbox((0, 16), (-2.5, -3.0, -4.0), (5.0, 5.0, 5.0))],
            )
        },
        vpart(
            "left_ear",
            Some(2),
            Vec3::new(1.5, -3.7071, -0.8787),
            vec![vbox((32, 0), (-1.0, -4.2929, -0.1213), (2.0, 5.0, 1.0))],
        ),
        vpart(
            "right_ear",
            Some(2),
            Vec3::new(-1.5, -3.7071, -0.8787),
            vec![vbox((26, 0), (-1.0, -4.2929, -0.1213), (2.0, 5.0, 1.0))],
        ),
        vpart(
            "frontlegs",
            Some(0),
            Vec3::new(0.0, -1.5349, -6.3108),
            vec![],
        ),
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_8, 0.0, 0.0),
            ..vpart(
                "right_front_leg",
                Some(5),
                Vec3::new(-2.0, 1.9239, 0.3827),
                vec![vbox((36, 18), (-0.9, -1.0, -0.9), (2.0, 4.0, 2.0))],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_8, 0.0, 0.0),
            ..vpart(
                "left_front_leg",
                Some(5),
                Vec3::new(2.0, 1.9239, 0.4827),
                vec![vbox((44, 18), (-1.0, -1.0, -1.0), (2.0, 4.0, 2.0))],
            )
        },
        vpart("backlegs", None, Vec3::new(0.0, 23.0, 4.0), vec![]),
        vpart("right_hind_leg", Some(8), Vec3::new(-3.0, 0.5, 0.0), vec![]),
        EntityPart {
            default_rotation: Vec3::new(0.0, std::f32::consts::FRAC_PI_8, 0.0),
            ..vpart(
                "right_haunch",
                Some(9),
                Vec3::new(0.0, -0.5, 0.0),
                vec![vbox((20, 24), (-1.0, 0.0, -5.0), (2.0, 1.0, 6.0))],
            )
        },
        vpart("left_hind_leg", Some(8), Vec3::new(3.0, 0.5, 0.0), vec![]),
        EntityPart {
            default_rotation: Vec3::new(0.0, -std::f32::consts::FRAC_PI_8, 0.0),
            ..vpart(
                "left_haunch",
                Some(11),
                Vec3::new(0.0, -0.5, 0.0),
                vec![vbox((36, 24), (-1.0, 0.0, -5.0), (2.0, 1.0, 6.0))],
            )
        },
    ]
}

pub fn bake_rabbit_model() -> BakedEntityModel {
    bake_model(rabbit_parts(), 64, 64)
}

/// Vanilla `BabyRabbitModel`, 32x32: deeper nesting with `_r1`
/// rotation-carrier parts.
pub(super) fn baby_rabbit_parts() -> Vec<EntityPart> {
    vec![
        vpart("body", None, Vec3::new(0.0, 23.0, 1.6), vec![]),
        EntityPart {
            default_rotation: Vec3::new(-std::f32::consts::FRAC_PI_6, 0.0, 0.0),
            ..vpart(
                "body_r1",
                Some(0),
                Vec3::new(0.0, -2.0, -1.6),
                vec![vbox((0, 8), (-2.0, -2.0, -3.0), (4.0, 3.0, 6.0))],
            )
        },
        vpart("tail", Some(0), Vec3::new(0.0, -2.2, 2.0), vec![]),
        EntityPart {
            default_rotation: Vec3::new(-std::f32::consts::FRAC_PI_6, 0.0, 0.0),
            ..vpart(
                "tail_r1",
                Some(2),
                Vec3::new(-0.1, 0.0, 0.0),
                vec![vbox((0, 21), (-1.4, -2.0268, -1.0177), (3.0, 3.0, 3.0))],
            )
        },
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, -5.0, -2.6),
            vec![vbox((0, 0), (-2.5, -3.0, -3.0), (5.0, 4.0, 4.0))],
        ),
        vpart(
            "right_ear",
            Some(4),
            Vec3::new(-1.5, -3.5, -0.5),
            vec![vbox((18, 0), (-1.0, -3.5, -0.5), (2.0, 4.0, 1.0))],
        ),
        vpart(
            "left_ear",
            Some(4),
            Vec3::new(1.5, -3.5, -0.5),
            vec![vbox((24, 0), (-1.0, -3.5, -0.5), (2.0, 4.0, 1.0))],
        ),
        vpart("frontlegs", Some(0), Vec3::new(0.0, -2.5, -2.6), vec![]),
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_8, 0.0, 0.0),
            ..vpart("left_front_leg", Some(7), Vec3::new(1.0, 1.0, -0.5), vec![])
        },
        EntityPart {
            default_rotation: Vec3::new(-std::f32::consts::FRAC_PI_8, 0.0, 0.0),
            ..vpart(
                "left_front_leg_r1",
                Some(8),
                Vec3::new(0.0, 1.0, 0.0),
                vec![vbox((18, 8), (-0.5, -1.5, -0.5), (1.0, 3.0, 1.0))],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_8, 0.0, 0.0),
            ..vpart(
                "right_front_leg",
                Some(7),
                Vec3::new(-1.0, 1.0, -0.5),
                vec![],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(-std::f32::consts::FRAC_PI_8, 0.0, 0.0),
            ..vpart(
                "right_front_leg_r1",
                Some(10),
                Vec3::new(0.0, 1.0, 0.0),
                vec![vbox((14, 8), (-0.5, -1.5, -0.5), (1.0, 3.0, 1.0))],
            )
        },
        vpart("backlegs", None, Vec3::new(0.0, 23.0, 2.0), vec![]),
        EntityPart {
            default_rotation: Vec3::new(0.0, std::f32::consts::PI, 0.0),
            ..vpart("left_hind_leg", Some(12), Vec3::new(1.5, 0.5, 0.5), vec![])
        },
        EntityPart {
            default_rotation: Vec3::new(0.0, -std::f32::consts::FRAC_PI_4, 0.0),
            ..vpart(
                "left_haunch",
                Some(13),
                Vec3::new(1.0, 0.0, 0.5),
                vec![vbox((10, 17), (-2.0, -0.5, 0.0), (2.0, 1.0, 3.0))],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(0.0, std::f32::consts::PI, 0.0),
            ..vpart(
                "right_hind_leg",
                Some(12),
                Vec3::new(-1.5, 0.5, 0.5),
                vec![],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(0.0, std::f32::consts::FRAC_PI_4, 0.0),
            ..vpart(
                "right_haunch",
                Some(15),
                Vec3::new(0.5, 0.0, -0.9),
                vec![vbox((0, 17), (-2.0, -0.5, 0.0), (2.0, 1.0, 3.0))],
            )
        },
    ]
}

pub fn bake_baby_rabbit_model() -> BakedEntityModel {
    bake_model(baby_rabbit_parts(), 32, 32)
}

/// The sniffer's six legs, children of `bone` (part 0), right side then left,
/// each front to hind, at `(-+x, y, -z/0/+z)`.
pub(super) fn sniffer_legs(
    x: f32,
    y: f32,
    z: f32,
    origin: (f32, f32, f32),
    size: (f32, f32, f32),
    tex: [(i32, i32); 6],
) -> impl Iterator<Item = EntityPart> {
    const NAMES: [&str; 6] = [
        "right_front_leg",
        "right_mid_leg",
        "right_hind_leg",
        "left_front_leg",
        "left_mid_leg",
        "left_hind_leg",
    ];
    NAMES
        .into_iter()
        .zip(tex)
        .enumerate()
        .map(move |(i, (name, tex))| {
            let side = if i < 3 { -x } else { x };
            let offset = Vec3::new(side, y, z * (i % 3) as f32 - z);
            vpart(name, Some(0), offset, vec![vbox(tex, origin, size)])
        })
}

/// Vanilla `SnifferModel.createBodyLayer`, 192x192. The legs hang off `bone`,
/// not `body`.
pub fn bake_sniffer_model() -> BakedEntityModel {
    let mut parts = vec![
        vpart("bone", None, Vec3::new(0.0, 5.0, 0.0), vec![]),
        vpart(
            "body",
            Some(0),
            Vec3::ZERO,
            vec![
                vbox((62, 68), (-12.5, -14.0, -20.0), (25.0, 29.0, 40.0)),
                ModelCube {
                    deformation: 0.5,
                    ..vbox((62, 0), (-12.5, -14.0, -20.0), (25.0, 24.0, 40.0))
                },
                vbox((87, 68), (-12.5, 12.0, -20.0), (25.0, 0.0, 40.0)),
            ],
        ),
    ];
    parts.extend(sniffer_legs(
        7.5,
        10.0,
        15.0,
        (-3.5, -1.0, -4.0),
        (7.0, 10.0, 8.0),
        [(32, 87), (32, 105), (32, 123), (0, 87), (0, 105), (0, 123)],
    ));
    parts.extend([
        vpart(
            "head",
            Some(1),
            Vec3::new(0.0, 6.5, -19.48),
            vec![
                vbox((8, 15), (-6.5, -7.5, -11.5), (13.0, 18.0, 11.0)),
                vbox((8, 4), (-6.5, 7.5, -11.5), (13.0, 0.0, 11.0)),
            ],
        ),
        vpart(
            "left_ear",
            Some(8),
            Vec3::new(6.51, -7.5, -4.51),
            vec![vbox((2, 0), (0.0, 0.0, -3.0), (1.0, 19.0, 7.0))],
        ),
        vpart(
            "right_ear",
            Some(8),
            Vec3::new(-6.51, -7.5, -4.51),
            vec![vbox((48, 0), (-1.0, 0.0, -3.0), (1.0, 19.0, 7.0))],
        ),
        vpart(
            "nose",
            Some(8),
            Vec3::new(0.0, -4.5, -11.5),
            vec![vbox((10, 45), (-6.5, -2.0, -9.0), (13.0, 2.0, 9.0))],
        ),
        vpart(
            "lower_beak",
            Some(8),
            Vec3::new(0.0, 2.5, -12.5),
            vec![vbox((10, 57), (-6.5, -7.0, -8.0), (13.0, 12.0, 9.0))],
        ),
    ]);
    bake_model(parts, 192, 192)
}

/// Vanilla `SniffletModel.createBodyLayer`, 128x128. Only the mesh is
/// vanilla's: `SnifferRenderer` wraps it in a plain `SnifferModel`, so
/// `SniffletModel.setupAnim`'s `BABY_TRANSFORM` never runs.
pub fn bake_snifflet_model() -> BakedEntityModel {
    let mut parts = vec![
        vpart("bone", None, Vec3::new(0.0, 24.0, 0.0), vec![]),
        vpart(
            "body",
            Some(0),
            Vec3::new(6.0, -3.0, -9.5),
            vec![
                ModelCube {
                    deformation: 0.25,
                    ..vbox((0, 35), (-13.0, -14.0, -0.5), (14.0, 14.0, 20.0))
                },
                vbox((0, 0), (-13.0, -14.0, -0.5), (14.0, 15.0, 20.0)),
                vbox((68, 0), (-13.0, 0.0, -0.5), (14.0, 0.0, 20.0)),
            ],
        ),
        vpart(
            "head",
            Some(1),
            Vec3::new(-6.0, -4.75, 0.0),
            vec![
                vbox((68, 20), (-5.0, -4.25, -7.5), (10.0, 9.0, 9.0)),
                vbox((88, 20), (-5.0, 3.75, -7.5), (10.0, 0.0, 9.0)),
            ],
        ),
        vpart(
            "left_ear",
            Some(2),
            Vec3::new(5.0, -4.25, -1.5),
            vec![vbox((104, 38), (0.0, 0.0, -2.0), (1.0, 11.0, 3.0))],
        ),
        vpart(
            "right_ear",
            Some(2),
            Vec3::new(-5.0, -4.25, -1.5),
            vec![vbox((96, 38), (-1.0, 0.0, -2.0), (1.0, 11.0, 3.0))],
        ),
        vpart(
            "nose",
            Some(2),
            Vec3::new(0.0, -1.25, -9.5),
            vec![vbox((68, 47), (-5.0, -3.0, -2.0), (10.0, 3.0, 4.0))],
        ),
        vpart(
            "lower_beak",
            Some(2),
            Vec3::new(0.0, 1.25, -9.5),
            vec![vbox((68, 38), (-5.0, -2.5, -2.0), (10.0, 5.0, 4.0))],
        ),
    ];
    parts.extend(sniffer_legs(
        4.0,
        -4.0,
        7.0,
        (-2.0, -1.0, -2.0),
        (4.0, 5.0, 4.0),
        [(0, 69), (0, 78), (0, 87), (16, 69), (16, 78), (16, 87)],
    ));
    bake_model(parts, 128, 128)
}
