//! Player, zombie family and humanoid armour models.

#[allow(unused_imports)]
use super::*;

/// A `PlayerModelPart` overlay: in vanilla `PlayerModel` a child of its base
/// part at `PartPose.ZERO`, the base box inflated at its own texture offset,
/// so each can be hidden alone.
pub struct PlayerOverlay {
    pub name: &'static str,
    pub part: PlayerModelPart,
    pub(super) base: &'static str,
    pub(super) tex_offset: (i32, i32),
    pub(super) inflate: f32,
}

/// Every overlay (the cape has none).
pub const PLAYER_OVERLAY_PARTS: [PlayerOverlay; 6] = [
    PlayerOverlay {
        name: "jacket",
        part: PlayerModelPart::Jacket,
        base: "body",
        tex_offset: (16, 32),
        inflate: 0.25,
    },
    PlayerOverlay {
        name: "left_sleeve",
        part: PlayerModelPart::LeftSleeve,
        base: "left_arm",
        tex_offset: (48, 48),
        inflate: 0.25,
    },
    PlayerOverlay {
        name: "right_sleeve",
        part: PlayerModelPart::RightSleeve,
        base: "right_arm",
        tex_offset: (40, 32),
        inflate: 0.25,
    },
    PlayerOverlay {
        name: "left_pants",
        part: PlayerModelPart::LeftPantsLeg,
        base: "left_leg",
        tex_offset: (0, 48),
        inflate: 0.25,
    },
    PlayerOverlay {
        name: "right_pants",
        part: PlayerModelPart::RightPantsLeg,
        base: "right_leg",
        tex_offset: (0, 32),
        inflate: 0.25,
    },
    PlayerOverlay {
        name: "hat",
        part: PlayerModelPart::Hat,
        base: "head",
        tex_offset: (32, 0),
        inflate: 0.5,
    },
];

/// `slim` is the 3px-wide-arm (Alex) layout; same texture offsets and pivots,
/// only the arm boxes differ.
pub fn bake_player_model(slim: bool) -> BakedEntityModel {
    let arm_w = if slim { 3.0 } else { 4.0 };
    let right_arm_ox = if slim { -2.0 } else { -3.0 };
    let part = |name: &str, offset: Vec3, origin: Vec3, size: Vec3, tex_offset| EntityPart {
        name: name.into(),
        offset,
        default_rotation: Vec3::ZERO,
        cubes: vec![ModelCube {
            origin,
            size,
            tex_offset,
            deformation: 0.0,
            mirror: false,
        }],
        parent: None,
    };
    let mut parts = vec![
        part(
            "head",
            Vec3::ZERO,
            Vec3::new(-4.0, -8.0, -4.0),
            Vec3::new(8.0, 8.0, 8.0),
            (0, 0),
        ),
        part(
            "body",
            Vec3::ZERO,
            Vec3::new(-4.0, 0.0, -2.0),
            Vec3::new(8.0, 12.0, 4.0),
            (16, 16),
        ),
        part(
            "right_arm",
            Vec3::new(-5.0, 2.0, 0.0),
            Vec3::new(right_arm_ox, -2.0, -2.0),
            Vec3::new(arm_w, 12.0, 4.0),
            (40, 16),
        ),
        part(
            "left_arm",
            Vec3::new(5.0, 2.0, 0.0),
            Vec3::new(-1.0, -2.0, -2.0),
            Vec3::new(arm_w, 12.0, 4.0),
            (32, 48),
        ),
        part(
            "right_leg",
            Vec3::new(-1.9, 12.0, 0.0),
            Vec3::new(-2.0, 0.0, -2.0),
            Vec3::new(4.0, 12.0, 4.0),
            (0, 16),
        ),
        part(
            "left_leg",
            Vec3::new(1.9, 12.0, 0.0),
            Vec3::new(-2.0, 0.0, -2.0),
            Vec3::new(4.0, 12.0, 4.0),
            (16, 48),
        ),
    ];
    for overlay in &PLAYER_OVERLAY_PARTS {
        let parent = part_index(&parts, overlay.base);
        let cube = ModelCube {
            tex_offset: overlay.tex_offset,
            deformation: overlay.inflate,
            ..parts[parent].cubes[0]
        };
        parts.push(EntityPart {
            name: overlay.name.into(),
            offset: Vec3::ZERO,
            default_rotation: Vec3::ZERO,
            cubes: vec![cube],
            parent: Some(parent),
        });
    }
    bake_model(parts, 64, 64)
}

/// Legacy single-arm humanoid layout (head/body/right_arm/left_arm/right_leg/
/// left_leg), shared by zombie and skeleton. `limb` builds the four limb cubes
/// so zombie (4-wide) and skeleton (2-wide thin) can differ while keeping
/// identical part names/order (required for shared animation indexing). `tex_h`
/// lets zombie use a 64-tall sheet and skeleton a 32-tall one.
pub(super) fn humanoid_parts(
    arm_cube_right: ModelCube,
    leg_cube_right: ModelCube,
    right_leg_x: f32,
) -> Vec<EntityPart> {
    // Pomme's `mirror` flag only flips UVs, so mirror the geometry origin
    // across x=0 too (vanilla `.mirror()` does both, e.g. arm origin -3 -> -1).
    let mirror_x = |c: ModelCube| ModelCube {
        mirror: true,
        ..mirror_x_geom(c)
    };
    let arm_cube_left = mirror_x(arm_cube_right);
    let leg_cube_left = mirror_x(leg_cube_right);
    vec![
        EntityPart {
            name: "head".into(),
            offset: Vec3::new(0.0, 0.0, 0.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![
                ModelCube {
                    origin: Vec3::new(-4.0, -8.0, -4.0),
                    size: Vec3::new(8.0, 8.0, 8.0),
                    tex_offset: (0, 0),
                    deformation: 0.0,
                    mirror: false,
                },
                // Hat / headwear outer layer (vanilla `HumanoidModel` head
                // child).
                ModelCube {
                    origin: Vec3::new(-4.0, -8.0, -4.0),
                    size: Vec3::new(8.0, 8.0, 8.0),
                    tex_offset: (32, 0),
                    deformation: 0.5,
                    mirror: false,
                },
            ],
            parent: None,
        },
        EntityPart {
            name: "body".into(),
            offset: Vec3::new(0.0, 0.0, 0.0),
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
        EntityPart {
            name: "right_arm".into(),
            offset: Vec3::new(-5.0, 2.0, 0.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![arm_cube_right],
            parent: None,
        },
        EntityPart {
            name: "left_arm".into(),
            offset: Vec3::new(5.0, 2.0, 0.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![arm_cube_left],
            parent: None,
        },
        EntityPart {
            name: "right_leg".into(),
            offset: Vec3::new(-right_leg_x, 12.0, 0.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![leg_cube_right],
            parent: None,
        },
        EntityPart {
            name: "left_leg".into(),
            offset: Vec3::new(right_leg_x, 12.0, 0.0),
            default_rotation: Vec3::ZERO,
            cubes: vec![leg_cube_left],
            parent: None,
        },
    ]
}

/// Zombie mesh parts: `HumanoidModel.createMesh` layout with 4×12×4 limbs.
pub(super) fn zombie_parts() -> Vec<EntityPart> {
    let arm = ModelCube {
        origin: Vec3::new(-3.0, -2.0, -2.0),
        size: Vec3::new(4.0, 12.0, 4.0),
        tex_offset: (40, 16),
        deformation: 0.0,
        mirror: false,
    };
    let leg = ModelCube {
        origin: Vec3::new(-2.0, 0.0, -2.0),
        size: Vec3::new(4.0, 12.0, 4.0),
        tex_offset: (0, 16),
        deformation: 0.0,
        mirror: false,
    };
    humanoid_parts(arm, leg, 1.9)
}

pub fn bake_zombie_model() -> BakedEntityModel {
    bake_model(zombie_parts(), 64, 64)
}

/// Vanilla `ModelLayers.GIANT`: the humanoid mesh `MeshTransformer.scaling(6)`.
pub fn bake_giant_model() -> BakedEntityModel {
    bake_scaled(zombie_parts(), 6.0, 64)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HumanoidArmorSlot {
    Head,
    Chest,
    Legs,
    Feet,
}

impl HumanoidArmorSlot {
    /// Head/chest/legs/feet, matching `EntityRenderInfo::armor` order.
    pub const ALL: [Self; 4] = [Self::Head, Self::Chest, Self::Legs, Self::Feet];
}

/// Vanilla `createArmorMeshSet`: the humanoid mesh inflated by the slot's
/// deformation (inner 0.5 for legs, outer 1.0 otherwise). Parts outside the
/// slot keep their place with no cubes, so the base model's animation applies.
pub(super) fn armor_parts(
    slot: HumanoidArmorSlot,
    right_leg_x: f32,
    leg_extend: f32,
) -> Vec<EntityPart> {
    let arm = ModelCube {
        origin: Vec3::new(-3.0, -2.0, -2.0),
        size: Vec3::new(4.0, 12.0, 4.0),
        tex_offset: (40, 16),
        deformation: 0.0,
        mirror: false,
    };
    let leg = ModelCube {
        origin: Vec3::new(-2.0, 0.0, -2.0),
        size: Vec3::new(4.0, 12.0, 4.0),
        tex_offset: (0, 16),
        deformation: leg_extend,
        mirror: false,
    };
    let mut parts = humanoid_parts(arm, leg, right_leg_x);
    inflate(
        &mut parts,
        if slot == HumanoidArmorSlot::Legs {
            0.5
        } else {
            1.0
        },
    );
    retain_humanoid_armor_slot(&mut parts, slot);
    parts
}

pub(super) fn retain_humanoid_armor_slot(parts: &mut [EntityPart], slot: HumanoidArmorSlot) {
    for part in parts {
        let visible = match slot {
            HumanoidArmorSlot::Head => part.name == "head",
            HumanoidArmorSlot::Chest => {
                matches!(part.name.as_str(), "body" | "right_arm" | "left_arm")
            }
            HumanoidArmorSlot::Legs => {
                matches!(part.name.as_str(), "body" | "right_leg" | "left_leg")
            }
            HumanoidArmorSlot::Feet => matches!(part.name.as_str(), "right_leg" | "left_leg"),
        };
        if !visible {
            part.cubes.clear();
        }
    }
}

/// Vanilla `HumanoidModel.createArmorMeshSet`.
pub fn humanoid_armor_parts(slot: HumanoidArmorSlot) -> Vec<EntityPart> {
    armor_parts(slot, 1.9, -0.1)
}

pub fn bake_humanoid_armor_model(slot: HumanoidArmorSlot) -> BakedEntityModel {
    bake_model(humanoid_armor_parts(slot), 64, 32)
}

/// Vanilla `ModelLayers.HUSK_ARMOR`: humanoid armor at the husk's 1.0625 scale.
pub fn bake_husk_armor_model(slot: HumanoidArmorSlot) -> BakedEntityModel {
    bake_scaled(humanoid_armor_parts(slot), 1.0625, 32)
}

/// Vanilla `ZombieVillagerModel.createArmorLayerSet`: head lowered to y -10,
/// body and legs extended by 0.1.
pub fn bake_zombie_villager_armor_model(slot: HumanoidArmorSlot) -> BakedEntityModel {
    let mut parts = armor_parts(slot, 2.0, 0.1);
    for part in &mut parts {
        match part.name.as_str() {
            "head" => {
                if let Some(head) = part.cubes.first_mut() {
                    head.origin.y = -10.0;
                }
            }
            "body" => inflate(std::slice::from_mut(part), 0.1),
            _ => {}
        }
    }
    bake_model(parts, 64, 32)
}

/// Vanilla `CubeDeformation` inflate applied mesh-wide (vanilla rebuilds
/// layer meshes at `createMesh(g)`): every cube grows by `g` on top of its
/// own deformation.
pub(super) fn inflate(parts: &mut [EntityPart], g: f32) {
    for part in parts {
        for cube in &mut part.cubes {
            cube.deformation += g;
        }
    }
}

/// Vanilla `BabyZombieModel.createBodyLayer(g)`: a dedicated 64x64 baby mesh
/// with its own UVs, not a scaled adult. `g` inflates everything but the
/// head, whose second cube is a fixed 0.25 overlay.
pub(super) fn baby_zombie_parts(g: f32) -> Vec<EntityPart> {
    let limb = |name: &str, pivot: Vec3, uv: (i32, i32), origin_y: f32, h: f32| {
        vpart(
            name,
            None,
            pivot,
            vec![ModelCube {
                deformation: g,
                ..vbox(uv, (-1.0, origin_y, -1.0), (2.0, h, 2.0))
            }],
        )
    };
    vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 17.5, 0.0),
            vec![ModelCube {
                deformation: g,
                ..vbox((16, 16), (-2.0, -2.5, -1.0), (4.0, 5.0, 2.0))
            }],
        ),
        vpart(
            "head",
            None,
            Vec3::new(0.0, 15.25, 0.0),
            vec![
                vbox((3, 3), (-3.0, -6.25, -3.0), (6.0, 6.0, 6.0)),
                ModelCube {
                    deformation: 0.25,
                    ..vbox((35, 3), (-3.0, -6.15, -3.0), (6.0, 6.0, 6.0))
                },
            ],
        ),
        limb("right_arm", Vec3::new(-3.0, 15.5, 0.0), (36, 16), -0.5, 5.0),
        limb("left_arm", Vec3::new(3.0, 15.5, 0.0), (28, 16), -0.5, 5.0),
        limb("right_leg", Vec3::new(-1.0, 20.0, 0.0), (8, 16), 0.0, 4.0),
        limb("left_leg", Vec3::new(1.0, 20.0, 0.0), (0, 16), 0.0, 4.0),
    ]
}

pub fn bake_baby_zombie_model() -> BakedEntityModel {
    bake_model(baby_zombie_parts(0.0), 64, 64)
}

/// Husk: the zombie mesh under vanilla's `MeshTransformer.scaling(1.0625)`
/// (`ModelLayers.HUSK`). The baby husk is NOT scaled.
pub fn bake_husk_model() -> BakedEntityModel {
    bake_scaled(zombie_parts(), 1.0625, 64)
}

/// Vanilla `DrownedModel.createBodyLayer(g)`: the zombie mesh with the left
/// arm and leg given their own UV regions instead of mirrored ones. `g` 0.25
/// is the clothing layer.
// TODO: swim pose and body pitch (`DrownedModel.setupAnim` swimAmount path)
// once a swim_amount ramp from the pose metadata exists.
pub fn bake_drowned_model(g: f32) -> BakedEntityModel {
    let mut parts = zombie_parts();
    // Vanilla gives the drowned's left limbs their own UV regions.
    let left_arm = part_index(&parts, "left_arm");
    parts[left_arm].cubes = vec![vbox((32, 48), (-1.0, -2.0, -2.0), (4.0, 12.0, 4.0))];
    let left_leg = part_index(&parts, "left_leg");
    parts[left_leg].cubes = vec![vbox((16, 48), (-2.0, 0.0, -2.0), (4.0, 12.0, 4.0))];
    inflate(&mut parts, g);
    bake_model(parts, 64, 64)
}

/// Vanilla `BabyDrownedModel` delegates to `BabyZombieModel` — zombie UVs,
/// not the drowned left-limb remap.
pub fn bake_baby_drowned_outer_model() -> BakedEntityModel {
    bake_model(baby_zombie_parts(0.25), 64, 64)
}

/// Vanilla `ZombieVillagerModel`: villager-shaped 10-tall head (the nose is a
/// cube inside the head part) and jacketed body on zombie-animated limbs,
/// 64x64 sheet. NOT villager-scaled (`LayerDefinitions` applies no
/// `villagerLikeScale` here).
pub(super) fn zombie_villager_parts() -> Vec<EntityPart> {
    vec![
        vpart(
            "head",
            None,
            Vec3::ZERO,
            vec![
                vbox((0, 0), (-4.0, -10.0, -4.0), (8.0, 10.0, 8.0)),
                // Nose.
                vbox((24, 0), (-1.0, -3.0, -6.0), (2.0, 4.0, 2.0)),
            ],
        ),
        vpart(
            "hat",
            Some(0),
            Vec3::ZERO,
            vec![ModelCube {
                deformation: 0.5,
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
            "body",
            None,
            Vec3::ZERO,
            vec![
                vbox((16, 20), (-4.0, 0.0, -3.0), (8.0, 12.0, 6.0)),
                // Jacket.
                ModelCube {
                    deformation: 0.05,
                    ..vbox((0, 38), (-4.0, 0.0, -3.0), (8.0, 20.0, 6.0))
                },
            ],
        ),
        vpart(
            "right_arm",
            None,
            Vec3::new(-5.0, 2.0, 0.0),
            vec![vbox((44, 22), (-3.0, -2.0, -2.0), (4.0, 12.0, 4.0))],
        ),
        vpart(
            "left_arm",
            None,
            Vec3::new(5.0, 2.0, 0.0),
            vec![ModelCube {
                mirror: true,
                ..vbox((44, 22), (-1.0, -2.0, -2.0), (4.0, 12.0, 4.0))
            }],
        ),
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

pub fn bake_zombie_villager_model(no_hat: bool) -> BakedEntityModel {
    let mut parts = zombie_villager_parts();
    if no_hat {
        clear_head_subtree(&mut parts);
    }
    bake_model(parts, 64, 64)
}

/// Vanilla `BabyZombieVillagerModel`: hand-authored 64x64 baby mesh with real
/// arm/leg parts (humanoid-animated, unlike the crossed-arm baby villager).
/// The hat_rim hangs off the head, not the hat.
pub(super) fn baby_zombie_villager_parts() -> Vec<EntityPart> {
    let limb = |name: &str, pivot: Vec3, uv: (i32, i32), h: f32| {
        vpart(
            name,
            None,
            pivot,
            vec![vbox(uv, (-1.0, -0.5, -1.0), (2.0, h, 2.0))],
        )
    };
    let mut parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 18.75, 0.0),
            vec![
                vbox((0, 15), (-2.0, -2.75, -1.5), (4.0, 5.0, 3.0)),
                ModelCube {
                    deformation: 0.1,
                    ..vbox((16, 22), (-2.0, -2.75, -1.5), (4.0, 6.0, 3.0))
                },
            ],
        ),
        vpart(
            "head",
            None,
            Vec3::new(0.0, 16.0, 0.0),
            vec![vbox((0, 0), (-4.0, -8.0, -3.5), (8.0, 8.0, 7.0))],
        ),
    ];
    let head = Some(part_index(&parts, "head"));
    parts.extend([
        vpart(
            "hat",
            head,
            Vec3::new(0.0, -4.0, 0.0),
            vec![ModelCube {
                deformation: 0.3,
                ..vbox((0, 31), (-4.0, -4.0, -3.5), (8.0, 8.0, 7.0))
            }],
        ),
        vpart(
            "hat_rim",
            head,
            Vec3::new(0.0, -4.5, 0.0),
            vec![vbox((0, 46), (-7.0, -0.5, -6.0), (14.0, 1.0, 12.0))],
        ),
        vpart(
            "nose",
            head,
            Vec3::new(0.0, -1.0, -4.0),
            vec![vbox((23, 0), (-1.0, -1.0, -0.5), (2.0, 2.0, 1.0))],
        ),
        limb("right_arm", Vec3::new(-3.0, 15.5, 0.0), (24, 15), 5.0),
        limb("left_arm", Vec3::new(3.0, 15.5, 0.0), (16, 15), 5.0),
        limb("right_leg", Vec3::new(-1.0, 21.5, 0.0), (8, 23), 3.0),
        limb("left_leg", Vec3::new(1.0, 21.5, 0.0), (0, 23), 3.0),
    ]);
    parts
}

pub fn bake_baby_zombie_villager_model(no_hat: bool) -> BakedEntityModel {
    let mut parts = baby_zombie_villager_parts();
    if no_hat {
        clear_head_subtree(&mut parts);
    }
    bake_model(parts, 64, 64)
}

/// Bakes a flat part list under a synthetic cubeless root scaled by `factor`
/// (vanilla `MeshTransformer.scaling` applied at render time, so UVs stay on
/// the unscaled boxes). `factor` 1.0 still adds the root so scaled and
/// unscaled bakes share one part order.
pub(super) fn bake_root_scaled(
    parts: Vec<EntityPart>,
    factor: f32,
    tex_w: u32,
    tex_h: u32,
) -> BakedEntityModel {
    let mut all = vec![vpart(
        "root",
        None,
        Vec3::new(0.0, MODEL_REBASE_Y * (1.0 - factor), 0.0),
        vec![],
    )];
    all.extend(parts.into_iter().map(|mut part| {
        part.parent = Some(part.parent.map_or(0, |p| p + 1));
        part
    }));
    let mut model = bake_model(all, tex_w, tex_h);
    model.part_scales[0] = factor;
    model
}

#[cfg(test)]
mod follow_tests {
    use glam::Vec3;

    use super::*;

    /// A pack's head: its pivot moved and turned, with a bone of its own.
    fn pack_model() -> BakedEntityModel {
        let part = |name: &str, offset: Vec3, parent| EntityPart {
            name: name.into(),
            offset,
            default_rotation: Vec3::ZERO,
            cubes: Vec::new(),
            parent,
        };
        bake_model(
            vec![
                part("body", Vec3::new(0.0, 2.0, 0.0), None),
                part("head", Vec3::new(0.0, -3.0, 1.0), Some(0)),
                part("jaw", Vec3::new(0.0, 1.0, -2.0), Some(1)),
            ],
            64,
            64,
        )
    }

    #[test]
    fn armour_follows_a_pack_models_animated_parts() {
        let wearer = pack_model();
        let anim = PartAnim {
            rotation: vec![(1, Vec3::new(0.4, -0.3, 0.1))],
            translation: vec![(1, Vec3::new(0.5, 0.0, 0.0))],
            scale: Vec::new(),
        };
        let wearer_transforms = wearer.compute_part_transforms(&anim);
        let helmet = bake_humanoid_armor_model(HumanoidArmorSlot::Head);
        let rest = PartAnim::default();
        let mut out = Vec::new();
        assert!(helmet.follow_transforms_into(&wearer, &wearer_transforms, &rest, &mut out));
        assert_eq!(out.len(), helmet.parts.len());
        let own = helmet.compute_part_transforms(&rest);
        for (j, part) in helmet.parts.iter().enumerate() {
            match part.name.as_str() {
                // Where the pack's animated head is, nested under its body.
                "head" => assert!(out[j].abs_diff_eq(wearer_transforms[1], 1e-6)),
                "body" => assert!(out[j].abs_diff_eq(wearer_transforms[0], 1e-6)),
                // Parts the pack lacks hang from their parent as they would.
                _ => match part.parent {
                    Some(p) => {
                        assert!(out[j].abs_diff_eq(out[p] * own[p].inverse() * own[j], 1e-4))
                    }
                    None => assert!(out[j].abs_diff_eq(own[j], 1e-6)),
                },
            }
        }
    }

    #[test]
    fn nothing_to_follow_without_shared_names() {
        let wearer = bake_model(
            vec![EntityPart {
                name: "shell".into(),
                offset: Vec3::ZERO,
                default_rotation: Vec3::ZERO,
                cubes: Vec::new(),
                parent: None,
            }],
            64,
            64,
        );
        let transforms = wearer.compute_part_transforms(&PartAnim::default());
        let helmet = bake_humanoid_armor_model(HumanoidArmorSlot::Head);
        let mut out = vec![glam::Mat4::IDENTITY];
        assert!(!helmet.follow_transforms_into(
            &wearer,
            &transforms,
            &PartAnim::default(),
            &mut out
        ));
        assert_eq!(out, [glam::Mat4::IDENTITY]);
    }
}
