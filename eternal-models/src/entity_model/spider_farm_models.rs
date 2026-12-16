//! Spider, cow, chicken and sheep models.

#[allow(unused_imports)]
use super::*;

/// Spider: head, two body segments, and eight legs with per-leg base rotations.
/// `SpiderModel.createSpiderBodyLayer`, 64×32 sheet.
pub fn bake_spider_model() -> BakedEntityModel {
    bake_model(spider_parts(), 64, 32)
}

/// Vanilla `ModelLayers.CAVE_SPIDER`: the spider mesh under
/// `MeshTransformer.scaling(0.7)`.
pub fn bake_cave_spider_model() -> BakedEntityModel {
    bake_root_scaled(spider_parts(), 0.7, 64, 32)
}

pub(super) fn spider_parts() -> Vec<EntityPart> {
    use std::f32::consts::{FRAC_PI_4, FRAC_PI_8};
    // Vanilla middle-leg z-rotation; not a named constant.
    const MID_Z_ROT: f32 = 0.58119464;
    let right_leg = ModelCube {
        origin: Vec3::new(-15.0, -1.0, -1.0),
        size: Vec3::new(16.0, 2.0, 2.0),
        tex_offset: (18, 0),
        deformation: 0.0,
        mirror: false,
    };
    let left_leg = ModelCube {
        origin: Vec3::new(-1.0, -1.0, -1.0),
        size: Vec3::new(16.0, 2.0, 2.0),
        tex_offset: (18, 0),
        deformation: 0.0,
        mirror: true,
    };
    // Base leg poses (x, z) and rotations (yRot, zRot) from vanilla PartPose.
    let leg = |name: &str, x: f32, z: f32, y_rot: f32, z_rot: f32, cube: ModelCube| EntityPart {
        name: name.into(),
        offset: Vec3::new(x, 15.0, z),
        default_rotation: Vec3::new(0.0, y_rot, z_rot),
        cubes: vec![cube],
        parent: None,
    };
    vec![
        EntityPart {
            name: "head".into(),
            offset: Vec3::new(0.0, 15.0, -3.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-4.0, -4.0, -8.0),
                size: Vec3::new(8.0, 8.0, 8.0),
                tex_offset: (32, 4),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "body0".into(),
            offset: Vec3::new(0.0, 15.0, 0.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-3.0, -3.0, -3.0),
                size: Vec3::new(6.0, 6.0, 6.0),
                tex_offset: (0, 0),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "body1".into(),
            offset: Vec3::new(0.0, 15.0, 9.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-5.0, -4.0, -6.0),
                size: Vec3::new(10.0, 8.0, 12.0),
                tex_offset: (0, 12),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        leg(
            "right_hind_leg",
            -4.0,
            2.0,
            FRAC_PI_4,
            -FRAC_PI_4,
            right_leg,
        ),
        leg("left_hind_leg", 4.0, 2.0, -FRAC_PI_4, FRAC_PI_4, left_leg),
        leg(
            "right_middle_hind_leg",
            -4.0,
            1.0,
            FRAC_PI_8,
            -MID_Z_ROT,
            right_leg,
        ),
        leg(
            "left_middle_hind_leg",
            4.0,
            1.0,
            -FRAC_PI_8,
            MID_Z_ROT,
            left_leg,
        ),
        leg(
            "right_middle_front_leg",
            -4.0,
            0.0,
            -FRAC_PI_8,
            -MID_Z_ROT,
            right_leg,
        ),
        leg(
            "left_middle_front_leg",
            4.0,
            0.0,
            FRAC_PI_8,
            MID_Z_ROT,
            left_leg,
        ),
        leg(
            "right_front_leg",
            -4.0,
            -1.0,
            -FRAC_PI_4,
            -FRAC_PI_4,
            right_leg,
        ),
        leg("left_front_leg", 4.0, -1.0, FRAC_PI_4, FRAC_PI_4, left_leg),
    ]
}

pub fn bake_cow_model() -> BakedEntityModel {
    let mut parts = vec![
        EntityPart {
            name: "head".into(),
            offset: Vec3::new(0.0, 4.0, -8.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![
                ModelCube {
                    origin: Vec3::new(-4.0, -4.0, -6.0),
                    size: Vec3::new(8.0, 8.0, 6.0),
                    tex_offset: (0, 0),
                    deformation: 0.0,
                    mirror: false,
                },
                ModelCube {
                    origin: Vec3::new(-3.0, 1.0, -7.0),
                    size: Vec3::new(6.0, 3.0, 1.0),
                    tex_offset: (1, 33),
                    deformation: 0.0,
                    mirror: false,
                },
                ModelCube {
                    origin: Vec3::new(-5.0, -5.0, -5.0),
                    size: Vec3::new(1.0, 3.0, 1.0),
                    tex_offset: (22, 0),
                    deformation: 0.0,
                    mirror: false,
                },
                ModelCube {
                    origin: Vec3::new(4.0, -5.0, -5.0),
                    size: Vec3::new(1.0, 3.0, 1.0),
                    tex_offset: (22, 0),
                    deformation: 0.0,
                    mirror: false,
                },
            ],
            parent: None,
        },
        EntityPart {
            name: "body".into(),
            offset: Vec3::new(0.0, 5.0, 2.0),
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_2, 0.0, 0.0),
            cubes: vec![
                ModelCube {
                    origin: Vec3::new(-6.0, -10.0, -7.0),
                    size: Vec3::new(12.0, 18.0, 10.0),
                    tex_offset: (18, 4),
                    deformation: 0.0,
                    mirror: false,
                },
                ModelCube {
                    origin: Vec3::new(-2.0, 2.0, -8.0),
                    size: Vec3::new(4.0, 6.0, 1.0),
                    tex_offset: (52, 0),
                    deformation: 0.0,
                    mirror: false,
                },
            ],
            parent: None,
        },
    ];
    let cow_leg_right = ModelCube {
        origin: Vec3::new(-2.0, 0.0, -2.0),
        size: Vec3::new(4.0, 12.0, 4.0),
        tex_offset: (0, 16),
        deformation: 0.0,
        mirror: false,
    };
    let cow_leg_left = ModelCube {
        mirror: true,
        ..cow_leg_right
    };
    parts.extend(quadruped_legs(
        4.0,
        12.0,
        -5.0,
        7.0,
        cow_leg_right,
        cow_leg_left,
    ));
    bake_model(parts, 64, 64)
}

pub fn bake_baby_cow_model() -> BakedEntityModel {
    let parts = vec![
        EntityPart {
            name: "head".into(),
            offset: Vec3::new(0.0, 13.569, -5.1667),
            default_rotation: Vec3::ZERO,
            cubes: vec![
                ModelCube {
                    origin: Vec3::new(-3.0, -4.569, -4.8333),
                    size: Vec3::new(6.0, 6.0, 5.0),
                    tex_offset: (0, 18),
                    deformation: 0.0,
                    mirror: false,
                },
                ModelCube {
                    origin: Vec3::new(3.0, -5.569, -3.8333),
                    size: Vec3::new(1.0, 2.0, 1.0),
                    tex_offset: (8, 29),
                    deformation: 0.0,
                    mirror: false,
                },
                ModelCube {
                    origin: Vec3::new(-4.0, -5.569, -3.8333),
                    size: Vec3::new(1.0, 2.0, 1.0),
                    tex_offset: (4, 29),
                    deformation: 0.0,
                    mirror: true,
                },
                ModelCube {
                    origin: Vec3::new(-2.0, -1.569, -5.8333),
                    size: Vec3::new(4.0, 3.0, 1.0),
                    tex_offset: (12, 29),
                    deformation: 0.0,
                    mirror: false,
                },
            ],
            parent: None,
        },
        EntityPart {
            name: "body".into(),
            offset: Vec3::new(3.0, 19.0, -5.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-7.0, -7.0, -1.0),
                size: Vec3::new(8.0, 6.0, 12.0),
                tex_offset: (0, 0),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "right_front_leg".into(),
            offset: Vec3::new(-2.5, 18.0, -3.5),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-1.5, 0.0, -1.5),
                size: Vec3::new(3.0, 6.0, 3.0),
                tex_offset: (22, 18),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "left_front_leg".into(),
            offset: Vec3::new(2.5, 18.0, -3.5),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-1.5, 0.0, -1.5),
                size: Vec3::new(3.0, 6.0, 3.0),
                tex_offset: (34, 18),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "right_hind_leg".into(),
            offset: Vec3::new(-2.5, 18.0, 3.5),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-1.5, 0.0, -1.5),
                size: Vec3::new(3.0, 6.0, 3.0),
                tex_offset: (22, 27),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "left_hind_leg".into(),
            offset: Vec3::new(2.5, 18.0, 3.5),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-1.5, 0.0, -1.5),
                size: Vec3::new(3.0, 6.0, 3.0),
                tex_offset: (34, 27),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
    ];

    bake_model(parts, 64, 64)
}

/// Vanilla `AdultChickenModel.createBaseChickenModel()`. The beak and wattle
/// are children with a zero pose in vanilla, so they fold into the head part.
/// Legs share identical UVs and are not mirrored (vanilla quirk).
pub(super) fn chicken_parts() -> Vec<EntityPart> {
    let leg = |name: &str, x: f32| {
        vpart(
            name,
            None,
            Vec3::new(x, 19.0, 1.0),
            vec![vbox((26, 0), (-1.0, 0.0, -3.0), (3.0, 5.0, 3.0))],
        )
    };
    let wing_cube = vbox((24, 13), (0.0, 0.0, -3.0), (1.0, 4.0, 6.0));
    let wing = |name: &str, x: f32, cube: ModelCube| {
        vpart(name, None, Vec3::new(x, 13.0, 0.0), vec![cube])
    };
    vec![
        vpart(
            "head",
            None,
            Vec3::new(0.0, 15.0, -4.0),
            vec![
                vbox((0, 0), (-2.0, -6.0, -2.0), (4.0, 6.0, 3.0)),
                // Beak.
                vbox((14, 0), (-2.0, -4.0, -4.0), (4.0, 2.0, 2.0)),
                // Wattle ("red_thing").
                vbox((14, 4), (-1.0, -2.0, -3.0), (2.0, 2.0, 2.0)),
            ],
        ),
        EntityPart {
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_2, 0.0, 0.0),
            ..vpart(
                "body",
                None,
                Vec3::new(0.0, 16.0, 0.0),
                vec![vbox((0, 9), (-3.0, -4.0, -3.0), (6.0, 8.0, 6.0))],
            )
        },
        leg("right_leg", -2.0),
        leg("left_leg", 1.0),
        wing("right_wing", -4.0, wing_cube),
        wing("left_wing", 4.0, mirror_x_geom(wing_cube)),
    ]
}

pub fn bake_chicken_model() -> BakedEntityModel {
    bake_model(chicken_parts(), 64, 32)
}

/// Vanilla `ColdChickenModel`: the base chicken plus a head crest and a
/// zero-width tail-feather plane.
pub fn bake_cold_chicken_model() -> BakedEntityModel {
    let mut parts = chicken_parts();
    // Head crest (its -2.015 z avoids z-fighting), then body tail feathers.
    parts
        .iter_mut()
        .find(|p| p.name == "head")
        .expect("chicken mesh has a head")
        .cubes
        .push(vbox((44, 0), (-3.0, -7.0, -2.015), (6.0, 3.0, 4.0)));
    parts
        .iter_mut()
        .find(|p| p.name == "body")
        .expect("chicken mesh has a body")
        .cubes
        .push(vbox((38, 9), (0.0, 3.0, -1.0), (0.0, 3.0, 5.0)));
    bake_model(parts, 64, 32)
}

/// Vanilla `BabyChickenModel`: a wholly separate 16x16 mesh with the head
/// fused into the body (so no head look). The wing pivots are X-flipped
/// relative to the adult (vanilla quirk; the legs are not).
pub fn bake_baby_chicken_model() -> BakedEntityModel {
    let leg = |name: &str, x: f32, shin_uv: (i32, i32), foot_uv: (i32, i32)| {
        vpart(
            name,
            None,
            Vec3::new(x, 22.0, 0.5),
            vec![
                vbox(shin_uv, (-0.5, 0.0, 0.0), (1.0, 2.0, 0.0)),
                vbox(foot_uv, (-0.5, 2.0, -1.0), (1.0, 0.0, 1.0)),
            ],
        )
    };
    let wing = |name: &str, x: f32, origin_x: f32, uv: (i32, i32)| {
        vpart(
            name,
            None,
            Vec3::new(x, 20.0, 0.0),
            vec![vbox(uv, (origin_x, 0.0, -1.0), (1.0, 0.0, 2.0))],
        )
    };
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 20.25, -1.25),
            vec![
                vbox((0, 0), (-2.0, -2.25, -0.75), (4.0, 4.0, 4.0)),
                // Beak.
                vbox((10, 8), (-1.0, -0.25, -1.75), (2.0, 1.0, 1.0)),
            ],
        ),
        leg("left_leg", 1.0, (2, 2), (0, 1)),
        leg("right_leg", -1.0, (0, 2), (0, 0)),
        wing("right_wing", 2.0, 0.0, (6, 8)),
        wing("left_wing", -2.0, -1.0, (4, 8)),
    ];
    bake_model(parts, 16, 16)
}

pub fn bake_sheep_model() -> BakedEntityModel {
    let mut parts = vec![
        EntityPart {
            name: "head".into(),
            offset: Vec3::new(0.0, 6.0, -8.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-3.0, -4.0, -6.0),
                size: Vec3::new(6.0, 6.0, 8.0),
                tex_offset: (0, 0),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "body".into(),
            offset: Vec3::new(0.0, 5.0, 2.0),
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_2, 0.0, 0.0),
            cubes: vec![ModelCube {
                origin: Vec3::new(-4.0, -10.0, -7.0),
                size: Vec3::new(8.0, 16.0, 6.0),
                tex_offset: (28, 8),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
    ];
    // Vanilla `createBodyMesh(12, false, /*mirrorRightLeg*/ true, ...)` —
    // sheep mirror the RIGHT legs, not the left.
    let sheep_leg_left = ModelCube {
        origin: Vec3::new(-2.0, 0.0, -2.0),
        size: Vec3::new(4.0, 12.0, 4.0),
        tex_offset: (0, 16),
        deformation: 0.0,
        mirror: false,
    };
    let sheep_leg_right = ModelCube {
        mirror: true,
        ..sheep_leg_left
    };
    parts.extend(quadruped_legs(
        3.0,
        12.0,
        -5.0,
        7.0,
        sheep_leg_right,
        sheep_leg_left,
    ));
    bake_model(parts, 64, 32)
}

pub fn bake_baby_sheep_model() -> BakedEntityModel {
    let parts = vec![
        EntityPart {
            name: "head".into(),
            offset: Vec3::new(0.0, 15.5, -2.5),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-2.5, -4.5, -3.5),
                size: Vec3::new(5.0, 5.0, 5.0),
                tex_offset: (0, 0),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "body".into(),
            offset: Vec3::new(0.0, 17.0, 0.5),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-3.0, -2.0, -4.5),
                size: Vec3::new(6.0, 4.0, 9.0),
                tex_offset: (0, 10),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "right_hind_leg".into(),
            offset: Vec3::new(-2.0, 19.0, 3.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-1.0, 0.0, -1.0),
                size: Vec3::new(2.0, 5.0, 2.0),
                tex_offset: (0, 23),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "left_hind_leg".into(),
            offset: Vec3::new(2.0, 19.0, 3.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-1.0, 0.0, -1.0),
                size: Vec3::new(2.0, 5.0, 2.0),
                tex_offset: (24, 12),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "right_front_leg".into(),
            offset: Vec3::new(-2.0, 19.0, -2.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-1.0, 0.0, -1.0),
                size: Vec3::new(2.0, 5.0, 2.0),
                tex_offset: (8, 23),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "left_front_leg".into(),
            offset: Vec3::new(2.0, 19.0, -2.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-1.0, 0.0, -1.0),
                size: Vec3::new(2.0, 5.0, 2.0),
                tex_offset: (24, 5),
                deformation: 0.0,
                mirror: false,
            }],
            parent: None,
        },
    ];

    bake_model(parts, 64, 32)
}

pub fn bake_sheep_wool_model() -> BakedEntityModel {
    let mut parts = vec![
        EntityPart {
            name: "head".into(),
            offset: Vec3::new(0.0, 6.0, -8.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![ModelCube {
                origin: Vec3::new(-3.0, -4.0, -4.0),
                size: Vec3::new(6.0, 6.0, 6.0),
                tex_offset: (0, 0),
                deformation: 0.6,
                mirror: false,
            }],
            parent: None,
        },
        EntityPart {
            name: "body".into(),
            offset: Vec3::new(0.0, 5.0, 2.0),
            default_rotation: Vec3::new(std::f32::consts::FRAC_PI_2, 0.0, 0.0),
            cubes: vec![ModelCube {
                origin: Vec3::new(-4.0, -10.0, -7.0),
                size: Vec3::new(8.0, 16.0, 6.0),
                tex_offset: (28, 8),
                deformation: 1.75,
                mirror: false,
            }],
            parent: None,
        },
    ];
    // Vanilla `SheepFurModel` shares one unmirrored cube across all four legs.
    let wool_leg = ModelCube {
        origin: Vec3::new(-2.0, 0.0, -2.0),
        size: Vec3::new(4.0, 6.0, 4.0),
        tex_offset: (0, 16),
        deformation: 0.5,
        mirror: false,
    };
    parts.extend(quadruped_legs(3.0, 12.0, -5.0, 7.0, wool_leg, wool_leg));
    bake_model(parts, 64, 32)
}

pub fn bake_sheep_wool_undercoat_model() -> BakedEntityModel {
    bake_sheep_model()
}

pub fn bake_baby_sheep_wool_model() -> BakedEntityModel {
    bake_baby_sheep_model()
}
