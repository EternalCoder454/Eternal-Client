//! Boat, rabbit, horse, squid, bat, sniffer and fish poses.

#[allow(unused_imports)]
use super::*;

/// Vanilla `AbstractBoatModel.setupAnim`'s `animatePaddle`: each paddle
/// swings and dips with its rowing time; its roll stays at rest.
/// Eternal: the reference its rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_boat_anim(
    model: &BakedEntityModel,
    rowing_time_left: f32,
    rowing_time_right: f32,
) -> PartAnim {
    use std::f32::consts::PI;
    let mut anim = PartAnim::default();
    for (i, part) in model.parts.iter().enumerate() {
        let (rowing_time, flip) = match part.name.as_str() {
            "left_paddle" => (rowing_time_left, false),
            "right_paddle" => (rowing_time_right, true),
            _ => continue,
        };
        let x_rot = clamped_lerp(
            ((-rowing_time).sin() + 1.0) / 2.0,
            -std::f32::consts::FRAC_PI_3,
            -0.261_799_4,
        );
        let y_rot = clamped_lerp(
            ((-rowing_time + 1.0).sin() + 1.0) / 2.0,
            -std::f32::consts::FRAC_PI_4,
            std::f32::consts::FRAC_PI_4,
        );
        let y_rot = if flip { PI - y_rot } else { y_rot };
        anim.rotation
            .push((i, Vec3::new(x_rot, y_rot, part.default_rotation.z)));
    }
    anim
}

/// Rabbit: head look plus the HOP keyframe animation (vanilla 26.2 rabbits
/// are keyframe-animated; there is no walk cycle).
// TODO: IDLE_HEAD_TILT keyframe animation (idle flavor only; head look covers
// the idle pose meanwhile).
pub fn compute_rabbit_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    hop_elapsed_secs: Option<f32>,
    is_baby: bool,
) -> PartAnim {
    let mut d = KfDeltas::new(model);
    d.set_rot(
        model,
        part_index(&model.parts, "head"),
        head_rotation(head_x_rot_deg, local_head_y_rot_deg),
    );
    let table = if is_baby {
        kf_table("baby_rabbit_hop")
    } else {
        kf_table("rabbit_hop")
    };
    apply_kf_anim(table, model, hop_elapsed_secs, &mut d);
    d.emit(model)
}

/// Which equine `setupAnim` hook set applies (`AbstractEquineModel` defaults
/// vs the `BabyHorseModel` / `BabyDonkeyModel` overrides).
#[derive(Clone, Copy, PartialEq)]
pub enum EquineKind {
    Adult,
    BabyHorse,
    BabyDonkey,
}

pub struct EquineAnimInputs {
    pub kind: EquineKind,
    /// Client-simulated springs (grass eating, rearing, feeding mouth sway),
    /// lerped.
    pub eat_anim: f32,
    pub stand_anim: f32,
    pub feeding_anim: f32,
    /// Tail swish (client-local `tailCounter` RNG).
    pub animate_tail: bool,
}

/// Vanilla `AbstractEquineModel.setupAnim` with the per-model hooks.
// TODO: the in-water 0.2x leg-cycle damping (`state.isInWater`).
/// Eternal: the reference its rig (`rigs/equine.jpm`) is tested against.
#[cfg(test)]
pub fn compute_equine_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    age_in_ticks: f32,
    inputs: &EquineAnimInputs,
) -> PartAnim {
    use std::f32::consts::PI;
    let kind = inputs.kind;
    let clamped_y_rot_rad = local_head_y_rot_deg.clamp(-20.0, 20.0).to_radians();
    let mut head_rot_x_rad = head_x_rot_deg.to_radians();
    if walk_speed > 0.2 {
        head_rot_x_rad += (walk_pos * 0.8).cos() * 0.15 * walk_speed;
    }
    let eating = inputs.eat_anim;
    let standing = inputs.stand_anim;
    let i_standing = 1.0 - standing;
    let feeding = inputs.feeding_anim;
    // `LivingEntity.getAgeScale` (0.5); `AbstractHorse.BABY_SCALE` 0.7 is
    // unused in vanilla.
    let age_scale = if kind == EquineKind::Adult { 1.0 } else { 0.5 };

    // Per-model hooks (vanilla `getLegStandAngle` etc.).
    let (stand_angle, leg_y_off, leg_z_off, leg_x_rot_off, tail_x_off) = match kind {
        EquineKind::Adult => (0.2617994, 12.0, 4.0, -std::f32::consts::FRAC_PI_3, 0.0),
        EquineKind::BabyHorse => (
            0.2617994,
            4.0,
            0.0,
            -std::f32::consts::FRAC_PI_3,
            -std::f32::consts::FRAC_PI_2,
        ),
        EquineKind::BabyDonkey => (
            std::f32::consts::FRAC_PI_3,
            1.0,
            0.5,
            0.0,
            -std::f32::consts::FRAC_PI_4,
        ),
    };
    // The baby donkey forces a -30 degree pitch and a 90 degree eating angle.
    let (effective_pitch, eat_pose_angle) = if kind == EquineKind::BabyDonkey {
        ((-30.0f32).to_radians(), std::f32::consts::FRAC_PI_2)
    } else {
        (head_rot_x_rad, 2.1816616)
    };

    let sin_age = age_in_ticks.sin();
    let stand_or_eat = standing.max(eating);
    let base_head_angle = (1.0 - stand_or_eat)
        * (std::f32::consts::FRAC_PI_6 + effective_pitch + feeding * sin_age * 0.05);
    let head_parts_x = standing * (0.2617994 + effective_pitch)
        + eating * (eat_pose_angle + sin_age * 0.05)
        + base_head_angle;
    let head_parts_y = clamped_y_rot_rad * (standing + (1.0 - stand_or_eat));

    // `animateHeadPartsPlacement` deltas from the per-mesh default pivot:
    // `y += lerp(eating, lerp(standing, 0, y_stand), y_eat)` and an absolute
    // z lerp toward `z_to` from the mesh's default z.
    let head_parts_t = match kind {
        EquineKind::Adult => Vec3::new(
            0.0,
            lerp(eating, lerp(standing, 0.0, -8.0), 7.0),
            standing * (-4.0 - (-12.0)),
        ),
        EquineKind::BabyHorse => Vec3::new(
            0.0,
            lerp(eating, lerp(standing, 0.0, -2.0), 2.0),
            standing * (-4.0 - (-6.0)),
        ),
        // Baby donkey lerps y absolutely from its default -3.
        EquineKind::BabyDonkey => {
            Vec3::new(0.0, eating * (-1.2 - (-3.0)), standing * (-3.6 - (-5.0)))
        }
    };

    let leg_anim1 = (walk_pos * 0.6662 + PI).cos();
    let leg_x_rot = leg_anim1 * 0.8 * walk_speed;
    let stand_leg_angle = stand_angle * standing;
    let bob = (age_in_ticks * 0.6 + PI).cos();
    // Vanilla assigns the `r`-named value to the LEFT front leg (naming
    // quirk) — ported verbatim.
    let front_left_x = (leg_x_rot_off + bob) * standing + leg_x_rot * i_standing;
    let front_right_x = (leg_x_rot_off - bob) * standing - leg_x_rot * i_standing;
    let hind_left_x = stand_leg_angle - leg_anim1 * 0.5 * walk_speed * i_standing;
    let hind_right_x = stand_leg_angle + leg_anim1 * 0.5 * walk_speed * i_standing;
    let front_leg_t = Vec3::new(0.0, -leg_y_off * standing, leg_z_off * standing);
    // Vanilla copies the left front leg's pivot onto the right absolutely
    // (`rightFrontLeg.z = leftFrontLeg.z`); only the baby donkey's defaults
    // differ (left -5.3, right -5.4), so re-base the right leg by the gap.
    let front_right_t = if kind == EquineKind::BabyDonkey {
        front_leg_t + Vec3::new(0.0, 0.0, -5.3 - (-5.4))
    } else {
        front_leg_t
    };

    // `BabyDonkeyModel.offsetLegPositionWhenStanding`, incl. vanilla's
    // left-leg read for the right leg.
    let (hind_left_t, hind_right_t) = if kind == EquineKind::BabyDonkey {
        let left_y = 3.5 + standing * (-0.3 - 3.5);
        let right_y = left_y + standing * (-0.3 - left_y);
        (
            Vec3::new(0.0, left_y - 3.5, 0.0),
            Vec3::new(0.0, right_y - 3.5, 0.0),
        )
    } else {
        (Vec3::ZERO, Vec3::ZERO)
    };

    let tail_x = tail_x_off + std::f32::consts::FRAC_PI_6 + walk_speed * 0.75;
    let tail_y_rot = if inputs.animate_tail {
        (age_in_ticks * 0.7).cos()
    } else {
        0.0
    };
    let tail_t = Vec3::new(0.0, walk_speed * age_scale, walk_speed * 2.0 * age_scale);

    let mut anim = PartAnim::default();
    for (i, part) in model.parts.iter().enumerate() {
        let (rot, tr) = match part.name.as_str() {
            "head_parts" => (vanilla_rot(head_parts_x, head_parts_y, 0.0), head_parts_t),
            "body" => (
                Vec3::new(standing * -std::f32::consts::FRAC_PI_4, 0.0, 0.0),
                Vec3::ZERO,
            ),
            "left_front_leg" => (Vec3::new(front_left_x, 0.0, 0.0), front_leg_t),
            "right_front_leg" => (Vec3::new(front_right_x, 0.0, 0.0), front_right_t),
            "left_hind_leg" => (Vec3::new(hind_left_x, 0.0, 0.0), hind_left_t),
            "right_hind_leg" => (Vec3::new(hind_right_x, 0.0, 0.0), hind_right_t),
            "tail" => (vanilla_rot(tail_x, tail_y_rot, 0.0), tail_t),
            _ => continue,
        };
        anim.rotation.push((i, rot));
        if tr != Vec3::ZERO {
            anim.translation.push((i, tr));
        }
    }
    anim
}

/// Squid (`SquidModel.setupAnim`): every tentacle pitches by the stroke
/// angle on top of its baked yaw.
/// Eternal: the reference its rig (`rigs/*.jpm`) is tested against.
#[cfg(test)]
pub fn compute_squid_anim(model: &BakedEntityModel, tentacle_angle: f32) -> PartAnim {
    let mut anim = PartAnim::default();
    for (i, part) in model.parts.iter().enumerate() {
        if part.name.starts_with("tentacle") {
            anim.rotation
                .push((i, vanilla_rot(tentacle_angle, part.default_rotation.y, 0.0)));
        }
    }
    anim
}

/// `BatAnimation.kf_table("bat_resting")` — a single-keyframe static pose (the
/// 180 degree head/body flip is the upside-down hang). 0.5s looping.
#[cfg(test)]
pub(super) static BAT_RESTING: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 0.5,
        looping: true,
        channels: &[
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 180.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.5, 0.0, Lin)],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 180.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.5, 0.0, Lin)],
            },
            KfChannel {
                part: "right_wing",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, -10.0, 0.0, Lin)],
            },
            KfChannel {
                part: "right_wing",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 1.0, Lin)],
            },
            KfChannel {
                part: "right_wing_tip",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, -120.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_wing",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 10.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_wing",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 1.0, Lin)],
            },
            KfChannel {
                part: "left_wing_tip",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 120.0, 0.0, Lin)],
            },
        ],
    }
};

/// `BatAnimation.kf_table("bat_flying")`, 0.5s looping.
#[cfg(test)]
pub(super) static BAT_FLYING: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 0.5,
        looping: true,
        channels: &[
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 20.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 2.0, 0.0, Lin),
                    kf(0.25, 0.0, 1.0, 0.0, Lin),
                    kf(0.375, 0.0, 0.0, 0.0, Lin),
                    kf(0.4583, 0.0, -1.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 40.0, 0.0, 0.0, Lin),
                    kf(0.25, 52.5, 0.0, 0.0, Lin),
                    kf(0.5, 40.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 2.0, 0.0, Lin),
                    kf(0.25, 0.0, 1.0, 0.0, Lin),
                    kf(0.375, 0.0, 0.0, 0.0, Lin),
                    kf(0.4583, 0.0, -1.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "feet",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 10.0, 0.0, 0.0, Lin),
                    kf(0.125, -21.25, 0.0, 0.0, Lin),
                    kf(0.25, -12.5, 0.0, 0.0, Lin),
                    kf(0.5, 10.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_wing",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 85.0, 0.0, Lin),
                    kf(0.125, 0.0, -55.0, 0.0, Lin),
                    kf(0.25, 0.0, 50.0, 0.0, Lin),
                    kf(0.375, 0.0, 70.0, 0.0, Lin),
                    kf(0.5, 0.0, 85.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_wing",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, -85.0, 0.0, Lin),
                    kf(0.125, 0.0, 55.0, 0.0, Lin),
                    kf(0.25, 0.0, -50.0, 0.0, Lin),
                    kf(0.375, 0.0, -70.0, 0.0, Lin),
                    kf(0.5, 0.0, -85.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_wing_tip",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 10.5, 0.0, Lin),
                    kf(0.0417, 0.0, 65.5, 0.0, Lin),
                    kf(0.2083, 0.0, -135.0, 0.0, Lin),
                    kf(0.5, 0.0, 10.5, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_wing_tip",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, -10.5, 0.0, Lin),
                    kf(0.0417, 0.0, -65.5, 0.0, Lin),
                    kf(0.2083, 0.0, 135.0, 0.0, Lin),
                    kf(0.5, 0.0, -10.5, 0.0, Lin),
                ],
            },
        ],
    }
};

/// Bat (`BatModel.setupAnim`): purely keyframe-driven; resting adds the
/// absolute head yaw before the keyframe offsets.
pub fn compute_bat_anim(
    model: &BakedEntityModel,
    local_head_y_rot_deg: f32,
    elapsed_secs: Option<f32>,
    resting: bool,
) -> PartAnim {
    let mut d = KfDeltas::new(model);
    if resting {
        d.set_rot(
            model,
            part_index(&model.parts, "head"),
            head_rotation(0.0, local_head_y_rot_deg),
        );
    }
    let table = if resting {
        kf_table("bat_resting")
    } else {
        kf_table("bat_flying")
    };
    apply_kf_anim(table, model, elapsed_secs, &mut d);
    d.emit(model)
}

/// Sniffer `AnimationState` clocks (seconds since start; `None` = stopped).
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct SnifferAnims {
    pub searching: bool,
    pub digging: Option<f32>,
    pub sniffing: Option<f32>,
    pub rising: Option<f32>,
    pub feeling_happy: Option<f32>,
    pub scenting: Option<f32>,
}

/// Vanilla `SnifferModel.setupAnim`, shared by the adult and snifflet meshes.
pub fn compute_sniffer_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    s: &SnifferAnims,
) -> PartAnim {
    let mut d = KfDeltas::new(model);
    d.set_rot(
        model,
        part_index(&model.parts, "head"),
        head_rotation(head_x_rot_deg, local_head_y_rot_deg),
    );
    let walk = if s.searching {
        kf_table("sniffer_sniff_search")
    } else {
        kf_table("sniffer_walk")
    };
    apply_kf_walk(walk, model, walk_pos, walk_speed, 9.0, 100.0, &mut d);
    apply_kf_anim(kf_table("sniffer_dig"), model, s.digging, &mut d);
    apply_kf_anim(kf_table("sniffer_longsniff"), model, s.sniffing, &mut d);
    apply_kf_anim(kf_table("sniffer_stand_up"), model, s.rising, &mut d);
    apply_kf_anim(kf_table("sniffer_happy"), model, s.feeling_happy, &mut d);
    apply_kf_anim(kf_table("sniffer_sniffsniff"), model, s.scenting, &mut d);
    d.emit(model)
}

/// The four fish (`CodModel`/`SalmonModel`/`TropicalFish*Model`/
/// `Pufferfish*Model` `setupAnim`). The pufferfish gate keeps the other
/// fishes' identically-named static pectoral fins on their default pose.
/// Eternal: the reference its rig (`rigs/fish.jpm`) is tested against.
#[cfg(test)]
pub fn compute_fish_anim(
    model: &BakedEntityModel,
    age_in_ticks: f32,
    is_in_water: bool,
    is_pufferfish: bool,
) -> PartAnim {
    let amp = if is_in_water { 1.0 } else { 1.5 };
    let mut anim = PartAnim::default();
    for (i, part) in model.parts.iter().enumerate() {
        let rot = match part.name.as_str() {
            "tail_fin" | "tail" => Vec3::new(0.0, -amp * 0.45 * (0.6 * age_in_ticks).sin(), 0.0),
            "body_back" => {
                let (a, ang) = if is_in_water { (1.0, 1.0) } else { (1.3, 1.7) };
                Vec3::new(0.0, -a * 0.25 * (ang * 0.6 * age_in_ticks).sin(), 0.0)
            }
            "right_fin" | "right_blue_fin" if is_pufferfish => {
                Vec3::new(0.0, 0.0, -0.2 + 0.4 * (age_in_ticks * 0.2).sin())
            }
            "left_fin" | "left_blue_fin" if is_pufferfish => {
                Vec3::new(0.0, 0.0, 0.2 - 0.4 * (age_in_ticks * 0.2).sin())
            }
            _ => continue,
        };
        anim.rotation.push((i, rot));
    }
    anim
}
