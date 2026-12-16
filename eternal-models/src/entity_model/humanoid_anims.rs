//! Poses of humanoids, quadrupeds, golems, skeletons, spiders, villagers,
//! endermen and witches.

#[allow(unused_imports)]
use super::*;

/// Vanilla `HumanoidModel.ArmPose`, for the poses Pomme draws.
// TODO: the two-handed and use poses (bow, crossbow, trident, spyglass,
// horn, brush, spear).
#[derive(Clone, Copy)]
pub enum HumanoidArmPose {
    Empty,
    Item,
    Block,
}

impl HumanoidArmPose {
    /// Vanilla `AvatarRenderer.getArmPose` for a hand holding an item or
    /// not, `blocking` while it's used with the `BLOCK` animation.
    pub fn for_hand(holding: bool, blocking: bool) -> Self {
        match (holding, blocking) {
            (false, _) => Self::Empty,
            (true, true) => Self::Block,
            (true, false) => Self::Item,
        }
    }

    /// Vanilla `poseRightArm`/`poseLeftArm`: `arm` is the arm's
    /// `(xRot, yRot, zRot)` so far, `head` the head's `(xRot, yRot)`.
    pub fn pose(self, arm: Vec3, right_arm: bool, head: Vec2) -> Vec3 {
        match self {
            Self::Empty => arm,
            Self::Item => Vec3::new(arm.x * 0.5 - 0.31415927, 0.0, arm.z),
            Self::Block => Vec3::new(
                arm.x * 0.5 - 0.9424779 + head.x.clamp(-1.3962634, 0.43633232),
                if right_arm { -30.0f32 } else { 30.0 }.to_radians()
                    + head.y.clamp(-FRAC_PI_6, FRAC_PI_6),
                arm.z,
            ),
        }
    }
}

/// Eternal: the reference its rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_humanoid_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    is_crouching: bool,
    is_passenger: bool,
) -> PartAnim {
    let mut anim = PartAnim::default();
    let crouch_arm_rot = if is_crouching { 0.4 } else { 0.0 };
    // `HumanoidModel.setupAnim`: a passenger's arms reach forward and its
    // legs sit out to the sides.
    let riding_arm_rot = if is_passenger { -0.628_318_55 } else { 0.0 };

    for (i, part) in model.parts.iter().enumerate() {
        let rot = match part.name.as_str() {
            "head" => head_rotation(head_x_rot_deg, local_head_y_rot_deg),
            "body" if is_crouching => Vec3::new(0.5, 0.0, 0.0),
            "right_arm" => Vec3::new(
                (walk_pos * 0.6662 + std::f32::consts::PI).cos() * 2.0 * walk_speed * 0.5
                    + crouch_arm_rot
                    + riding_arm_rot,
                0.0,
                0.0,
            ),
            "left_arm" => Vec3::new(
                (walk_pos * 0.6662).cos() * 2.0 * walk_speed * 0.5
                    + crouch_arm_rot
                    + riding_arm_rot,
                0.0,
                0.0,
            ),
            "right_leg" if is_passenger => Vec3::new(-1.413_716_7, 0.314_159_27, 0.078_539_82),
            "left_leg" if is_passenger => Vec3::new(-1.413_716_7, -0.314_159_27, -0.078_539_82),
            "right_leg" => Vec3::new((walk_pos * 0.6662).cos() * 1.4 * walk_speed, 0.0, 0.0),
            "left_leg" => Vec3::new(
                (walk_pos * 0.6662 + std::f32::consts::PI).cos() * 1.4 * walk_speed,
                0.0,
                0.0,
            ),
            _ => continue,
        };
        if is_crouching {
            let translation = match part.name.as_str() {
                "head" => Vec3::new(0.0, 4.2, 0.0),
                "body" | "right_arm" | "left_arm" => Vec3::new(0.0, 3.2, 0.0),
                "right_leg" | "left_leg" => Vec3::new(0.0, 0.0, 4.0),
                _ => Vec3::ZERO,
            };
            if translation != Vec3::ZERO {
                anim.translation.push((i, translation));
            }
        }
        anim.rotation.push((i, rot));
    }

    anim
}

pub fn compute_quadruped_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    head_y_offset: f32,
    head_x_rot_deg_override: Option<f32>,
) -> PartAnim {
    let mut anim = PartAnim::default();

    for (i, part) in model.parts.iter().enumerate() {
        let rot = match part.name.as_str() {
            "head" => head_rotation(
                head_x_rot_deg_override.unwrap_or(head_x_rot_deg),
                local_head_y_rot_deg,
            ),
            "right_hind_leg" => Vec3::new((walk_pos * 0.6662).cos() * 1.4 * walk_speed, 0.0, 0.0),
            "left_hind_leg" => Vec3::new(
                (walk_pos * 0.6662 + std::f32::consts::PI).cos() * 1.4 * walk_speed,
                0.0,
                0.0,
            ),
            "right_front_leg" => Vec3::new(
                (walk_pos * 0.6662 + std::f32::consts::PI).cos() * 1.4 * walk_speed,
                0.0,
                0.0,
            ),
            "left_front_leg" => Vec3::new((walk_pos * 0.6662).cos() * 1.4 * walk_speed, 0.0, 0.0),
            _ => continue,
        };
        if head_y_offset != 0.0 && part.name == "head" {
            anim.translation
                .push((i, Vec3::new(0.0, head_y_offset, 0.0)));
        }
        anim.rotation.push((i, rot));
    }

    anim
}

/// Chicken (`ChickenModel.setupAnim` + `AdultChickenModel.setupAnim`). The
/// baby model has no head part, so its match arm never fires there (vanilla
/// babies don't turn their heads either).
/// Eternal: the reference the rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_chicken_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    flap: f32,
    flap_speed: f32,
) -> PartAnim {
    let mut anim = PartAnim::default();
    let flap_angle = (flap.sin() + 1.0) * flap_speed;
    // The negation is vanilla's `+ PI` leg phase: cos(x + PI) = -cos(x).
    let leg_swing = (walk_pos * 0.6662).cos() * 1.4 * walk_speed;

    for (i, part) in model.parts.iter().enumerate() {
        let rot = match part.name.as_str() {
            "head" => head_rotation(head_x_rot_deg, local_head_y_rot_deg),
            "right_leg" => Vec3::new(leg_swing, 0.0, 0.0),
            "left_leg" => Vec3::new(-leg_swing, 0.0, 0.0),
            "right_wing" => Vec3::new(0.0, 0.0, flap_angle),
            "left_wing" => Vec3::new(0.0, 0.0, -flap_angle),
            _ => continue,
        };
        anim.rotation.push((i, rot));
    }

    anim
}

/// A vanilla `(xRot, yRot, zRot)` triple, passed through unchanged:
/// `compute_part_transforms` composes vanilla's ZYX order with the
/// render-space sign conjugation itself. Kept as a marker for vanilla-sourced
/// multi-axis rotations.
pub(super) fn vanilla_rot(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// The walk swing vanilla models share, `cos(pos * 0.6662 + phase) * 1.4 *
/// speed`.
pub(super) fn walk_swing(walk_pos: f32, walk_speed: f32, phase: f32) -> f32 {
    (walk_pos * 0.6662 + phase).cos() * 1.4 * walk_speed
}

/// Vanilla head look, `Ry(yaw)·Rx(pitch)`.
pub(super) fn head_rotation(head_x_rot_deg: f32, local_head_y_rot_deg: f32) -> Vec3 {
    vanilla_rot(
        head_x_rot_deg.to_radians(),
        local_head_y_rot_deg.to_radians(),
        0.0,
    )
}

/// Vanilla `Mth.lerp(delta, from, to)`.
pub fn lerp(delta: f32, from: f32, to: f32) -> f32 {
    from + delta * (to - from)
}

/// Vanilla `Mth.triangleWave`: -1..1 over `period` (Rust's `%` keeps the
/// dividend's sign like Java's).
pub fn triangle_wave(index: f32, period: f32) -> f32 {
    ((index % period - period * 0.5).abs() - period * 0.25) / (period * 0.25)
}

#[cfg(test)]
/// Vanilla `AnimationUtils.bobModelPart`: a gentle idle sway added to undead
/// arms. Returns the (xRot, zRot) delta; `side` is +1.0 for the right arm, -1.0
/// left.
pub(super) fn bob_arm(age_in_ticks: f32, side: f32) -> (f32, f32) {
    let z = side * ((age_in_ticks * 0.09).cos() * 0.05 + 0.05);
    let x = side * (age_in_ticks * 0.067).sin() * 0.05;
    (x, z)
}

/// Vanilla `AnimationUtils.animateZombieArms`: the right then left arm
/// rotations. `raise_arms` is false for a baby holding an item, whose arms
/// stay down.
// TODO: the `SPEAR` and `THROW_TRIDENT` arm poses it leaves the arms alone for.
#[cfg(test)]
pub(super) fn zombie_arms(aggressive: bool, raise_arms: bool, swing: f32) -> [Vec3; 2] {
    use std::f32::consts::PI;

    use eternal_core::util::mth_sin;
    let arm_drop = if raise_arms {
        -PI / if aggressive { 1.5 } else { 2.25 }
    } else {
        0.0
    };
    let attack_y = if raise_arms { 1.0 } else { -1.0 } * mth_sin(swing * PI);
    let attack_x = mth_sin((1.0 - (1.0 - swing) * (1.0 - swing)) * PI);
    let x_rot = arm_drop + attack_y * 1.2 - attack_x * 0.4;
    let y_rot = 0.1 - attack_y * 0.6;
    let side = if raise_arms { 1.0 } else { -1.0 };
    [
        Vec3::new(x_rot, -side * y_rot, 0.0),
        Vec3::new(x_rot, side * y_rot, 0.0),
    ]
}

/// Zombie: humanoid head/body/legs with `AnimationUtils.animateZombieArms`
/// (the zombie half of `ZombieModel.setupAttackAnimation`), then
/// `HumanoidModel`'s arm bob.
// TODO: the `super.setupAttackAnimation` swing it runs first (body twist,
// shoulder shift); `piglin.rs` has it as `humanoid_attack`.
#[allow(clippy::too_many_arguments)]
/// Eternal: the reference its rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_zombie_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    aggressive: bool,
    raise_arms: bool,
    age_in_ticks: f32,
    attack_time: f32,
) -> PartAnim {
    use std::f32::consts::PI;
    let mut anim = PartAnim::default();
    let [right, left] = zombie_arms(aggressive, raise_arms, attack_time);

    for (i, part) in model.parts.iter().enumerate() {
        let rot = match part.name.as_str() {
            "head" => head_rotation(head_x_rot_deg, local_head_y_rot_deg),
            "right_arm" => {
                let (bx, bz) = bob_arm(age_in_ticks, 1.0);
                right + Vec3::new(bx, 0.0, bz)
            }
            "left_arm" => {
                let (bx, bz) = bob_arm(age_in_ticks, -1.0);
                left + Vec3::new(bx, 0.0, bz)
            }
            "right_leg" => Vec3::new((walk_pos * 0.6662).cos() * 1.4 * walk_speed, 0.0, 0.0),
            "left_leg" => Vec3::new((walk_pos * 0.6662 + PI).cos() * 1.4 * walk_speed, 0.0, 0.0),
            _ => continue,
        };
        anim.rotation.push((i, rot));
    }

    anim
}

/// Vanilla `IronGolemModel.setupAnim`: triangle-wave limb swing, the attack
/// punch (both arms, 10-tick countdown) and the flower-offer hold (right arm,
/// 400-tick countdown). `attack_ticks` is already partial-tick adjusted.
/// Eternal: the reference its rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_golem_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    attack_ticks: f32,
    offer_flower_ticks: u32,
) -> PartAnim {
    let mut anim = PartAnim::default();
    let swing = triangle_wave(walk_pos, 13.0);
    let (right_arm_x, left_arm_x) = if attack_ticks > 0.0 {
        let punch = -2.0 + 1.5 * triangle_wave(attack_ticks, 10.0);
        (punch, punch)
    } else if offer_flower_ticks > 0 {
        (
            -0.8 + 0.025 * triangle_wave(offer_flower_ticks as f32, 70.0),
            0.0,
        )
    } else {
        (
            (-0.2 + 1.5 * swing) * walk_speed,
            (-0.2 - 1.5 * swing) * walk_speed,
        )
    };

    for (i, part) in model.parts.iter().enumerate() {
        let rot = match part.name.as_str() {
            "head" => head_rotation(head_x_rot_deg, local_head_y_rot_deg),
            "right_arm" => Vec3::new(right_arm_x, 0.0, 0.0),
            "left_arm" => Vec3::new(left_arm_x, 0.0, 0.0),
            "right_leg" => Vec3::new(-1.5 * swing * walk_speed, 0.0, 0.0),
            "left_leg" => Vec3::new(1.5 * swing * walk_speed, 0.0, 0.0),
            _ => continue,
        };
        anim.rotation.push((i, rot));
    }
    anim
}

/// Allay `AllayRenderState` inputs beyond the shared look and walk.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct AllayAnims {
    pub dancing: bool,
    pub spinning: bool,
    pub spinning_progress: f32,
    pub holding_progress: f32,
}

/// Vanilla `AllayModel.setupAnim`.
/// Eternal: the reference its rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_allay_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    age_in_ticks: f32,
    a: &AllayAnims,
) -> PartAnim {
    use std::f32::consts::{FRAC_PI_3, FRAC_PI_4, PI};
    let flap = age_in_ticks * 20.0f32.to_radians() + walk_pos;
    let flap_amount = flap.cos() * PI * 0.15 + walk_speed;
    let idle_bob = age_in_ticks * 9.0f32.to_radians();
    let flying = (walk_speed / 0.3).min(1.0);
    let idle = 1.0 - flying;
    let holding = a.holding_progress;

    let mut root = Vec3::ZERO;
    let head = if a.dancing {
        let dance = age_in_ticks * 8.0f32.to_radians() + walk_speed;
        let unspun = 1.0 - a.spinning_progress;
        if a.spinning {
            root.y = PI * 4.0 * a.spinning_progress;
        }
        root.z = dance.cos() * 16.0f32.to_radians() * unspun;
        Vec3::new(
            0.0,
            dance.cos() * 30.0f32.to_radians() * unspun,
            dance.cos() * 14.0f32.to_radians() * unspun,
        )
    } else {
        head_rotation(head_x_rot_deg, local_head_y_rot_deg)
    };
    let wing_x = 0.43633232 * idle;
    let arm_x = holding * lerp(flying, -FRAC_PI_3, -1.134464);
    let arm_bob = 0.43633232 - (idle_bob + 4.712389).cos() * PI * 0.075 * idle * (1.0 - holding);
    let mut anim = PartAnim::default();
    for (i, part) in model.parts.iter().enumerate() {
        let rot = match part.name.as_str() {
            "root" => {
                anim.translation
                    .push((i, Vec3::new(0.0, idle_bob.cos() * 0.25 * idle, 0.0)));
                root
            }
            "head" => head,
            "body" => Vec3::new(flying * FRAC_PI_4, 0.0, 0.0),
            "right_wing" => Vec3::new(wing_x, -FRAC_PI_4 + flap_amount, 0.0),
            "left_wing" => Vec3::new(wing_x, FRAC_PI_4 - flap_amount, 0.0),
            "right_arm" => Vec3::new(arm_x, 0.27925268 * holding, arm_bob),
            "left_arm" => Vec3::new(arm_x, -0.27925268 * holding, -arm_bob),
            _ => continue,
        };
        anim.rotation.push((i, rot));
    }
    anim
}

/// Vanilla `SnowGolemModel.setupAnim`: the upper body turns a quarter of the
/// head yaw and carries the arms round with it.
/// Eternal: the reference its rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_snow_golem_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
) -> PartAnim {
    let body_y = local_head_y_rot_deg.to_radians() * 0.25;
    let (sin, cos) = body_y.sin_cos();
    let mut anim = PartAnim::default();
    for (i, part) in model.parts.iter().enumerate() {
        let rest = part.default_rotation;
        let (rot, pos) = match part.name.as_str() {
            "head" => (head_rotation(head_x_rot_deg, local_head_y_rot_deg), None),
            "upper_body" => (Vec3::new(0.0, body_y, 0.0), None),
            "left_arm" => (
                Vec3::new(rest.x, body_y, rest.z),
                Some(Vec3::new(cos * 5.0, part.offset.y, -sin * 5.0)),
            ),
            "right_arm" => (
                Vec3::new(rest.x, body_y + std::f32::consts::PI, rest.z),
                Some(Vec3::new(-cos * 5.0, part.offset.y, sin * 5.0)),
            ),
            _ => continue,
        };
        anim.rotation.push((i, rot));
        if let Some(pos) = pos {
            anim.translation.push((i, pos - part.offset));
        }
    }
    anim
}

/// Copper golem `AnimationState` clocks (seconds since start; `None` =
/// stopped).
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct CopperGolemAnims {
    pub holding_item: bool,
    pub idle: Option<f32>,
    pub get_item: Option<f32>,
    pub get_no_item: Option<f32>,
    pub drop_item: Option<f32>,
    pub drop_no_item: Option<f32>,
}

/// Vanilla `CopperGolemModel.setupAnim`.
pub fn compute_copper_golem_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    c: &CopperGolemAnims,
) -> PartAnim {
    let mut d = KfDeltas::new(model);
    d.set_rot(
        model,
        part_index(&model.parts, "head"),
        head_rotation(head_x_rot_deg, local_head_y_rot_deg),
    );
    let walk = if c.holding_item {
        kf_table("copper_golem_walk_item")
    } else {
        kf_table("copper_golem_walk")
    };
    apply_kf_walk(walk, model, walk_pos, walk_speed, 2.0, 2.5, &mut d);
    if c.holding_item {
        // `poseHeldItemArmsIfStill`; `side` mirrors the left arm's limits.
        for (name, side) in [("right_arm", -1.0f32), ("left_arm", 1.0)] {
            let idx = part_index(&model.parts, name);
            let r = &mut d.rot[idx];
            r.x = r.x.min(-0.87266463);
            r.y = side * (side * r.y).max(0.1134464);
            r.z = side * (side * r.z).max(0.064577185);
            d.touched_rot[idx] = true;
        }
    }
    for (anim, clock) in [
        (kf_table("copper_golem_idle"), c.idle),
        (
            kf_table("copper_golem_chest_interaction_noitem_get"),
            c.get_item,
        ),
        (
            kf_table("copper_golem_chest_interaction_noitem_noget"),
            c.get_no_item,
        ),
        (
            kf_table("copper_golem_chest_interaction_item_drop"),
            c.drop_item,
        ),
        (
            kf_table("copper_golem_chest_interaction_item_nodrop"),
            c.drop_no_item,
        ),
    ] {
        apply_kf_anim(anim, model, clock, &mut d);
    }
    d.emit(model)
}

/// Vanilla `SkeletonModel.setupAnim`: standard humanoid limb swing. An
/// aggressive skeleton with a bow takes `HumanoidModel`'s `BOW_AND_ARROW` aim
/// pose tracking the head; with anything else it holds both arms out and
/// swings them with `attack_time`.
// TODO: the aim pose is hardcoded right-handed; vanilla keys it off the main
// arm. `HumanoidModel.setupAttackAnimation`'s swing (body twist, shoulder
// shift) is missing.
#[allow(clippy::too_many_arguments)]
/// Eternal: the reference its rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_skeleton_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    aggressive: bool,
    holding_bow: bool,
    age_in_ticks: f32,
    attack_time: f32,
) -> PartAnim {
    use std::f32::consts::{FRAC_PI_2, PI};
    let mut anim = PartAnim::default();
    let head_x = head_x_rot_deg.to_radians();
    let head_y = local_head_y_rot_deg.to_radians();
    let swing2 = (attack_time * PI).sin();
    let swing = ((1.0 - (1.0 - attack_time) * (1.0 - attack_time)) * PI).sin();
    let melee_x = -FRAC_PI_2 - (swing2 * 1.2 - swing * 0.4);
    let melee_y = 0.1 - swing2 * 0.6;

    // Every arm pose ends with `HumanoidModel`'s bob; the melee pose
    // overwrites the arms and bobs them again (`AnimationUtils.bobArms`).
    let bobbed = |rot: Vec3, side: f32| {
        let (bx, bz) = bob_arm(age_in_ticks, side);
        rot + Vec3::new(bx, 0.0, bz)
    };

    for (i, part) in model.parts.iter().enumerate() {
        let rot = match part.name.as_str() {
            "head" => head_rotation(head_x_rot_deg, local_head_y_rot_deg),
            // `poseRightArm` BOW_AND_ARROW (right-handed): both arms point
            // where the head looks, the off hand swung slightly inward.
            "right_arm" if aggressive && holding_bow => {
                bobbed(Vec3::new(-FRAC_PI_2 + head_x, -0.1 + head_y, 0.0), 1.0)
            }
            "left_arm" if aggressive && holding_bow => bobbed(
                Vec3::new(-FRAC_PI_2 + head_x, 0.1 + head_y + 0.4, 0.0),
                -1.0,
            ),
            "right_arm" if aggressive => bobbed(Vec3::new(melee_x, -melee_y, 0.0), 1.0),
            "left_arm" if aggressive => bobbed(Vec3::new(melee_x, melee_y, 0.0), -1.0),
            "right_arm" => bobbed(
                Vec3::new((walk_pos * 0.6662 + PI).cos() * walk_speed, 0.0, 0.0),
                1.0,
            ),
            "left_arm" => bobbed(
                Vec3::new((walk_pos * 0.6662).cos() * walk_speed, 0.0, 0.0),
                -1.0,
            ),
            "right_leg" => Vec3::new((walk_pos * 0.6662).cos() * 1.4 * walk_speed, 0.0, 0.0),
            "left_leg" => Vec3::new((walk_pos * 0.6662 + PI).cos() * 1.4 * walk_speed, 0.0, 0.0),
            _ => continue,
        };
        anim.rotation.push((i, rot));
    }

    anim
}

/// Spider: head tracking plus the eight-leg gait from `SpiderModel.setupAnim`.
/// Each leg's final rotation is its base pose (`default_rotation`) plus a swing
/// (yRot) and step (zRot) term; four phase offsets stagger the legs.
/// Eternal: the reference the rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_spider_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
) -> PartAnim {
    use std::f32::consts::{FRAC_PI_2, PI};
    let mut anim = PartAnim::default();

    let pos = walk_pos * 0.6662;
    // Per-leg-group swing (yaw) and step (vertical) terms; right legs add, left
    // legs subtract (vanilla `+=`/`-=`).
    let swing = |phase: f32| -((pos * 2.0 + phase).cos() * 0.4) * walk_speed;
    let step = |phase: f32| ((pos + phase).sin() * 0.4).abs() * walk_speed;
    let three_half_pi = 3.0 * FRAC_PI_2;

    let leg_rot = |full_y: f32, full_z: f32| vanilla_rot(0.0, full_y, full_z);

    for (i, part) in model.parts.iter().enumerate() {
        let base = part.default_rotation;
        let rot = match part.name.as_str() {
            "head" => head_rotation(head_x_rot_deg, local_head_y_rot_deg),
            "right_hind_leg" => leg_rot(base.y + swing(0.0), base.z + step(0.0)),
            "left_hind_leg" => leg_rot(base.y - swing(0.0), base.z - step(0.0)),
            "right_middle_hind_leg" => leg_rot(base.y + swing(PI), base.z + step(PI)),
            "left_middle_hind_leg" => leg_rot(base.y - swing(PI), base.z - step(PI)),
            "right_middle_front_leg" => {
                leg_rot(base.y + swing(FRAC_PI_2), base.z + step(FRAC_PI_2))
            }
            "left_middle_front_leg" => leg_rot(base.y - swing(FRAC_PI_2), base.z - step(FRAC_PI_2)),
            "right_front_leg" => {
                leg_rot(base.y + swing(three_half_pi), base.z + step(three_half_pi))
            }
            "left_front_leg" => {
                leg_rot(base.y - swing(three_half_pi), base.z - step(three_half_pi))
            }
            _ => continue,
        };
        anim.rotation.push((i, rot));
    }

    anim
}

/// Villager: head look, legs at half the humanoid swing, arms static (crossed
/// pose in the default rotation). When unhappy the head shakes "no" and looks
/// down (vanilla `VillagerModel.setupAnim`). Part names are shared by the
/// adult and baby models.
pub fn compute_villager_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    is_unhappy: bool,
    age_in_ticks: f32,
) -> PartAnim {
    let mut anim = PartAnim::default();

    for (i, part) in model.parts.iter().enumerate() {
        let rot = match part.name.as_str() {
            "head" => {
                if is_unhappy {
                    // zRot = shake, yRot = yaw, xRot = 0.4 (looking down).
                    vanilla_rot(
                        0.4,
                        local_head_y_rot_deg.to_radians(),
                        0.3 * (0.45 * age_in_ticks).sin(),
                    )
                } else {
                    head_rotation(head_x_rot_deg, local_head_y_rot_deg)
                }
            }
            "right_leg" => Vec3::new((walk_pos * 0.6662).cos() * 1.4 * walk_speed * 0.5, 0.0, 0.0),
            "left_leg" => Vec3::new(
                (walk_pos * 0.6662 + std::f32::consts::PI).cos() * 1.4 * walk_speed * 0.5,
                0.0,
                0.0,
            ),
            _ => continue,
        };
        anim.rotation.push((i, rot));
    }

    anim
}

/// Vanilla `EndermanModel.setupAnim` on top of the humanoid walk: limb x-swing
/// halved and clamped to +-0.4 AFTER the arm bob, tiny fixed leg y/z splay,
/// and the creepy head raise (the hat counter-shifts so the inset overlay
/// stays put).
// TODO: carried-block arm pose and the humanoid attack swing once carried
// blocks / attack animation land.
#[allow(clippy::too_many_arguments)]
/// Eternal: the reference its rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_enderman_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    age_in_ticks: f32,
    is_creepy: bool,
    carrying: bool,
) -> PartAnim {
    let mut anim = PartAnim::default();
    let half_clamp = |x: f32| (x * 0.5).clamp(-0.4, 0.4);
    // Left limbs are the exact negation of the right (vanilla's `+ PI` swing
    // phase and `side = -1` bob), and `half_clamp` is odd, so one value per
    // pair suffices. The vanilla 2.0 * 0.5 arm-swing factors cancel.
    let swing = (walk_pos * 0.6662).cos();
    let (bob_x, bob_z) = bob_arm(age_in_ticks, 1.0);
    let arm_x = half_clamp(bob_x - swing * walk_speed);
    let leg_x = half_clamp(swing * 1.4 * walk_speed);

    for (i, part) in model.parts.iter().enumerate() {
        let rot = match part.name.as_str() {
            "head" => {
                if is_creepy {
                    anim.translation.push((i, Vec3::new(0.0, -5.0, 0.0)));
                }
                head_rotation(head_x_rot_deg, local_head_y_rot_deg)
            }
            "hat" => {
                if is_creepy {
                    anim.translation.push((i, Vec3::new(0.0, 5.0, 0.0)));
                }
                continue;
            }
            // Holding a block, both arms reach forward.
            "right_arm" if carrying => Vec3::new(-0.5, 0.0, 0.05),
            "left_arm" if carrying => Vec3::new(-0.5, 0.0, -0.05),
            "right_arm" => Vec3::new(arm_x, 0.0, bob_z),
            "left_arm" => Vec3::new(-arm_x, 0.0, -bob_z),
            "right_leg" => Vec3::new(leg_x, 0.005, 0.005),
            "left_leg" => Vec3::new(-leg_x, -0.005, -0.005),
            _ => continue,
        };
        anim.rotation.push((i, rot));
    }

    anim
}

/// Vanilla `WitchModel.setupAnim`: the villager pose (`super.setupAnim`) plus
/// the nose. `nose_wobble_speed` is `0.01 * (entity_id % 10)` -- an id
/// divisible by 10 means a still nose (vanilla). Drinking overrides only the
/// x rotation and pivot; the z wobble keeps going.
#[allow(clippy::too_many_arguments)]
/// Eternal: the reference its rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_witch_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    age_in_ticks: f32,
    nose_wobble_speed: f32,
    is_holding_item: bool,
) -> PartAnim {
    let mut anim = compute_villager_anim(
        model,
        head_x_rot_deg,
        local_head_y_rot_deg,
        walk_pos,
        walk_speed,
        false,
        age_in_ticks,
    );

    for (i, part) in model.parts.iter().enumerate() {
        if part.name == "nose" {
            let (sin, cos) = (age_in_ticks * nose_wobble_speed).sin_cos();
            let mut rot = Vec3::new(sin * 4.5_f32.to_radians(), 0.0, cos * 2.5_f32.to_radians());
            if is_holding_item {
                // Vanilla moves the nose pivot from (0, -2, 0) to
                // (0, 1, -1.5); the translation is additive.
                anim.translation.push((i, Vec3::new(0.0, 3.0, -1.5)));
                rot.x = -0.9;
            }
            anim.rotation.push((i, rot));
        }
    }

    anim
}
