//! Wolf and cat poses.

#[allow(unused_imports)]
use super::*;

/// Inputs for the wolf pose (`WolfModel.setupAnim` + the adult/baby
/// overrides).
pub struct WolfAnimInputs {
    pub is_sitting: bool,
    pub is_angry: bool,
    pub is_baby: bool,
    /// Vanilla `getTailAngle()` in radians, resolved by the caller.
    pub tail_angle: f32,
    /// Beg head tilt (`getHeadRollAngle`), radians.
    pub head_roll_angle: f32,
    /// Wet-shake progress 0..2 (`getShakeAnim`), lerped.
    pub shake_anim: f32,
}

/// The head-to-tail shake ripple (`WolfRenderState.getBodyRollAngle`).
#[cfg(test)]
pub(super) fn wolf_body_roll(shake_anim: f32, offset: f32) -> f32 {
    use std::f32::consts::PI;
    let progress = ((shake_anim + offset) / 1.8).clamp(0.0, 1.0);
    (progress * PI).sin() * (progress * PI * 11.0).sin() * 0.15 * PI
}

/// Eternal: the reference its rig (`rigs/wolf.jpm`) is tested against.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn compute_wolf_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    inputs: &WolfAnimInputs,
) -> PartAnim {
    use std::f32::consts::{FRAC_PI_2, PI};
    let mut anim = PartAnim::default();
    let age_scale = if inputs.is_baby { 0.5 } else { 1.0 };
    let roll = |offset: f32| wolf_body_roll(inputs.shake_anim, offset);
    // Beg tilt + shake stack on the head segment.
    let head_z = inputs.head_roll_angle + roll(0.0);
    let tail_wag = if inputs.is_angry {
        0.0
    } else {
        walk_swing(walk_pos, walk_speed, 0.0)
    };
    let walk = |phase| walk_swing(walk_pos, walk_speed, phase);

    for (i, part) in model.parts.iter().enumerate() {
        let name = part.name.as_str();
        let rot = match name {
            // Adult: look on the container, shake/beg on real_head. Baby: all
            // on head (it has no real_head).
            "head" if inputs.is_baby => vanilla_rot(
                head_x_rot_deg.to_radians(),
                local_head_y_rot_deg.to_radians(),
                head_z,
            ),
            "head" => head_rotation(head_x_rot_deg, local_head_y_rot_deg),
            "real_head" => Vec3::new(0.0, 0.0, head_z),
            "body" => {
                let x = if inputs.is_sitting {
                    // Baby `setSittingPose` subtracts a further PI/2.
                    if inputs.is_baby {
                        std::f32::consts::FRAC_PI_4 - FRAC_PI_2
                    } else {
                        std::f32::consts::FRAC_PI_4
                    }
                } else if inputs.is_baby {
                    0.0
                } else {
                    FRAC_PI_2
                };
                if inputs.is_sitting {
                    anim.translation
                        .push((i, Vec3::new(0.0, 4.0 * age_scale, -2.0 * age_scale)));
                }
                vanilla_rot(x, 0.0, roll(-0.16))
            }
            "upper_body" => {
                if inputs.is_sitting {
                    // Vanilla shifts the mane down 2 unscaled by age.
                    anim.translation.push((i, Vec3::new(0.0, 2.0, 0.0)));
                    vanilla_rot(1.2566371, 0.0, roll(-0.08))
                } else {
                    vanilla_rot(FRAC_PI_2, 0.0, roll(-0.08))
                }
            }
            "tail" => {
                if inputs.is_sitting {
                    anim.translation
                        .push((i, Vec3::new(0.0, 9.0 * age_scale, -2.0 * age_scale)));
                }
                let z = if inputs.is_baby { roll(-0.2) } else { 0.0 };
                vanilla_rot(inputs.tail_angle, tail_wag, z)
            }
            "real_tail" => Vec3::new(0.0, 0.0, roll(-0.2)),
            "right_hind_leg" | "left_hind_leg" => {
                if inputs.is_sitting {
                    anim.translation
                        .push((i, Vec3::new(0.0, 6.7 * age_scale, -5.0 * age_scale)));
                    Vec3::new(4.712389, 0.0, 0.0)
                } else {
                    let phase = if name == "right_hind_leg" { 0.0 } else { PI };
                    Vec3::new(walk(phase), 0.0, 0.0)
                }
            }
            "right_front_leg" | "left_front_leg" => {
                if inputs.is_sitting {
                    let dx = if name == "right_front_leg" {
                        0.01
                    } else {
                        -0.01
                    };
                    anim.translation
                        .push((i, Vec3::new(dx * age_scale, 1.0 * age_scale, 0.0)));
                    Vec3::new(5.811947, 0.0, 0.0)
                } else {
                    let phase = if name == "right_front_leg" { PI } else { 0.0 };
                    Vec3::new(walk(phase), 0.0, 0.0)
                }
            }
            _ => continue,
        };
        anim.rotation.push((i, rot));
    }

    anim
}

/// Inputs for the feline pose (`AdultFelineModel`/`BabyFelineModel`
/// `setupAnim`). Ocelots pass everything but crouch/sprint as false/zero.
pub struct FelineAnimInputs {
    pub is_crouching: bool,
    pub is_sprinting: bool,
    pub is_sitting: bool,
    pub lie_down_amount: f32,
    pub lie_down_amount_tail: f32,
    pub relax_state_one_amount: f32,
    pub is_baby: bool,
}

/// Ported line-by-line from the two vanilla `setupAnim` bodies; the adult and
/// baby sitting/lying blocks differ materially. Vanilla's `rotLerp` here is a
/// plain lerp (every span is far below the wrap threshold).
/// Eternal: the reference its rig (`rigs/feline.jpm`) is tested against.
#[cfg(test)]
pub fn compute_feline_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    inputs: &FelineAnimInputs,
) -> PartAnim {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_6, PI};
    let b = inputs.is_baby;
    let age = if b { 0.5 } else { 1.0 };

    // Vanilla-space euler + pivot-delta accumulators, seeded from the mesh
    // defaults (vanilla resetPose) with the head look applied.
    let mut head = Vec3::new(
        head_x_rot_deg.to_radians(),
        local_head_y_rot_deg.to_radians(),
        0.0,
    );
    let mut head_t = Vec3::ZERO;
    let mut body_x = if b { 0.0 } else { FRAC_PI_2 };
    let mut body_t = Vec3::ZERO;
    let mut tail1 = Vec3::new(if b { -0.567232 } else { 0.9 }, 0.0, 0.0);
    let mut tail1_t = Vec3::ZERO;
    let mut tail2_x = 0.0f32;
    let mut tail2_t = Vec3::ZERO;
    let mut lhl = Vec3::ZERO;
    let mut rhl = Vec3::ZERO;
    let mut lfl = Vec3::ZERO;
    let mut rfl = Vec3::ZERO;
    let mut lhl_t = Vec3::ZERO;
    let mut rhl_t = Vec3::ZERO;
    let mut lfl_t = Vec3::ZERO;
    let mut rfl_t = Vec3::ZERO;
    let tail1_default_y = if b { 19.107 } else { 15.0 };
    let tail2_default_y = if b { 0.0 } else { 20.0 };

    if inputs.is_crouching {
        body_t.y += 1.0 * age;
        head_t.y += 2.0 * age;
        tail1_t.y += 1.0 * age;
        tail2_t.y += -4.0 * age;
        tail2_t.z += 2.0 * age;
        tail1.x = FRAC_PI_2;
        tail2_x = FRAC_PI_2;
    } else if inputs.is_sprinting {
        // Vanilla copies the pivot absolutely: tail2.y = tail1.y.
        tail2_t.y = (tail1_default_y + tail1_t.y) - tail2_default_y;
        tail2_t.z += 2.0 * age;
        tail1.x = FRAC_PI_2;
        tail2_x = FRAC_PI_2;
    }

    if !inputs.is_sitting {
        if !b {
            body_x = FRAC_PI_2;
        }
        let pos = walk_pos * 0.6662;
        if inputs.is_sprinting {
            lhl.x = pos.cos() * walk_speed;
            rhl.x = (pos + 0.3).cos() * walk_speed;
            lfl.x = (pos + PI + 0.3).cos() * walk_speed;
            rfl.x = (pos + PI).cos() * walk_speed;
            tail2_x = 1.7278761 + 0.31415927 * walk_pos.cos() * walk_speed;
        } else {
            lhl.x = pos.cos() * walk_speed;
            rhl.x = (pos + PI).cos() * walk_speed;
            lfl.x = (pos + PI).cos() * walk_speed;
            rfl.x = pos.cos() * walk_speed;
            let sway = if inputs.is_crouching {
                0.47123894
            } else {
                FRAC_PI_4
            };
            tail2_x = 1.7278761 + sway * walk_pos.cos() * walk_speed;
        }
    } else if b {
        body_x += -0.43633232;
        body_t.y += 1.25;
        head_t.z += 0.75;
        tail1.x += 0.5454154;
        tail1_t.y += 4.0;
        tail1_t.z -= 0.9;
        lhl_t.z -= 0.9;
        rhl_t.z -= 0.9;
    } else {
        body_x = FRAC_PI_4;
        body_t.y += -4.0 * age;
        body_t.z += 5.0 * age;
        head_t.y += -3.3 * age;
        head_t.z += 1.0 * age;
        tail1_t.y += 8.0 * age;
        tail1_t.z += -2.0 * age;
        tail2_t.y += 2.0 * age;
        tail2_t.z += -0.8 * age;
        tail1.x = 1.7278761;
        tail2_x = 2.670354;
        lfl.x = -0.15707964;
        lfl_t.y += 2.0 * age;
        lfl_t.z -= 2.0 * age;
        rfl.x = -0.15707964;
        rfl_t.y += 2.0 * age;
        rfl_t.z -= 2.0 * age;
        lhl.x = -FRAC_PI_2;
        lhl_t.y += 3.0 * age;
        lhl_t.z -= 4.0 * age;
        rhl.x = -FRAC_PI_2;
        rhl_t.y += 3.0 * age;
        rhl_t.z -= 4.0 * age;
    }

    let a = inputs.lie_down_amount;
    let at = inputs.lie_down_amount_tail;
    if a > 0.0 {
        if b {
            body_t.x += 1.0;
            head.x = lerp(a, head.x, 0.17453292);
            head.z = lerp(a, head.z, -1.3089969);
            head_t += Vec3::new(1.5, 0.75, -0.5);
            rfl.x = -FRAC_PI_4;
            rfl_t += Vec3::new(3.5, -0.5, 0.0);
            lfl.x = -FRAC_PI_2;
            lfl_t += Vec3::new(1.5, -1.0, -2.0);
            rhl = Vec3::new(0.6981317, 0.34906584, -0.34906584);
            rhl_t += Vec3::new(2.5, -0.25, 0.5);
            lhl_t += Vec3::new(1.5, 0.0, -1.0);
            // Vanilla `+=` on a rotLerp result (double-applies); ported
            // verbatim.
            tail1.x += lerp(at, tail1.x, -FRAC_PI_6);
            tail1.y += lerp(at, tail1.y, 0.0);
            tail1.z += lerp(at, tail1.z, -0.17453292);
            tail1_t += Vec3::new(1.0, 0.5, -0.25);
        } else {
            head.z = lerp(a, head.z, -1.2707963);
            head.y = lerp(a, head.y, 1.2707963);
            lfl.x = -1.2707963;
            rfl.x = -0.47079635;
            rfl.z = -0.2;
            rfl_t.x += age;
            lhl.x = -0.4;
            rhl.x = 0.5;
            rhl.z = -0.5;
            rhl_t.x += 0.8 * age;
            rhl_t.y += 2.0 * age;
            tail1.x = lerp(at, tail1.x, 0.8);
            tail2_x = lerp(at, tail2_x, -0.4);
        }
    }
    let r = inputs.relax_state_one_amount;
    if r > 0.0 {
        head.x = lerp(r, head.x, -0.58177644);
    }

    let mut anim = PartAnim::default();
    for (i, part) in model.parts.iter().enumerate() {
        let (rot, tr) = match part.name.as_str() {
            "head" => (vanilla_rot(head.x, head.y, head.z), head_t),
            "body" => (Vec3::new(body_x, 0.0, 0.0), body_t),
            "tail1" => (vanilla_rot(tail1.x, tail1.y, tail1.z), tail1_t),
            "tail2" => (Vec3::new(tail2_x, 0.0, 0.0), tail2_t),
            "left_hind_leg" => (vanilla_rot(lhl.x, lhl.y, lhl.z), lhl_t),
            "right_hind_leg" => (vanilla_rot(rhl.x, rhl.y, rhl.z), rhl_t),
            "left_front_leg" => (vanilla_rot(lfl.x, lfl.y, lfl.z), lfl_t),
            "right_front_leg" => (vanilla_rot(rfl.x, rfl.y, rfl.z), rfl_t),
            _ => continue,
        };
        anim.rotation.push((i, rot));
        if tr != Vec3::ZERO {
            anim.translation.push((i, tr));
        }
    }
    anim
}
