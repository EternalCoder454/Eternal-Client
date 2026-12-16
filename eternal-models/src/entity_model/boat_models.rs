//! Boat, raft and chest boat models.

#[allow(unused_imports)]
use super::*;

/// Vanilla `BoatModel.createPartsBuilder`'s hull and paddles, with
/// `createWaterPatch`'s patch as one more part.
pub(super) fn boat_parts() -> Vec<EntityPart> {
    use std::f32::consts::{FRAC_PI_2, PI};
    vec![
        rotated(
            vpart(
                "bottom",
                None,
                Vec3::new(0.0, 3.0, 1.0),
                vec![vbox((0, 0), (-14.0, -9.0, -3.0), (28.0, 16.0, 3.0))],
            ),
            Vec3::new(FRAC_PI_2, 0.0, 0.0),
        ),
        rotated(
            vpart(
                "back",
                None,
                Vec3::new(-15.0, 4.0, 4.0),
                vec![vbox((0, 19), (-13.0, -7.0, -1.0), (18.0, 6.0, 2.0))],
            ),
            Vec3::new(0.0, 3.0 * FRAC_PI_2, 0.0),
        ),
        rotated(
            vpart(
                "front",
                None,
                Vec3::new(15.0, 4.0, 0.0),
                vec![vbox((0, 27), (-8.0, -7.0, -1.0), (16.0, 6.0, 2.0))],
            ),
            Vec3::new(0.0, FRAC_PI_2, 0.0),
        ),
        rotated(
            vpart(
                "right",
                None,
                Vec3::new(0.0, 4.0, -9.0),
                vec![vbox((0, 35), (-14.0, -7.0, -1.0), (28.0, 6.0, 2.0))],
            ),
            Vec3::new(0.0, PI, 0.0),
        ),
        vpart(
            "left",
            None,
            Vec3::new(0.0, 4.0, 9.0),
            vec![vbox((0, 43), (-14.0, -7.0, -1.0), (28.0, 6.0, 2.0))],
        ),
        paddle("left_paddle", 62, 0, -5.0, 9.0, 0.0),
        paddle("right_paddle", 62, 20, -5.0, -9.0, PI),
        rotated(
            vpart(
                "water_patch",
                None,
                Vec3::new(0.0, -3.0, 1.0),
                vec![vbox((0, 0), (-14.0, -9.0, -3.0), (28.0, 16.0, 3.0))],
            ),
            Vec3::new(FRAC_PI_2, 0.0, 0.0),
        ),
    ]
}

/// A paddle: its shaft and blade, the blade facing out on `y_rot`'s side.
pub(super) fn paddle(name: &str, u: i32, v: i32, y: f32, z: f32, y_rot: f32) -> EntityPart {
    let blade_x = if y_rot == 0.0 { -1.001 } else { 0.001 };
    rotated(
        vpart(
            name,
            None,
            Vec3::new(3.0, y, z),
            vec![
                vbox((u, v), (-1.0, 0.0, -5.0), (2.0, 2.0, 18.0)),
                vbox((u, v), (blade_x, -3.0, 8.0), (1.0, 6.0, 7.0)),
            ],
        ),
        Vec3::new(0.0, y_rot, 0.196_349_55),
    )
}

/// Vanilla `RaftModel.createRaftModel`.
pub(super) fn raft_parts() -> Vec<EntityPart> {
    use std::f32::consts::{FRAC_PI_2, PI};
    vec![
        rotated(
            vpart(
                "bottom",
                None,
                Vec3::new(0.0, -2.1, 1.0),
                vec![
                    vbox((0, 0), (-14.0, -11.0, -4.0), (28.0, 20.0, 4.0)),
                    vbox((0, 0), (-14.0, -9.0, -8.0), (28.0, 16.0, 4.0)),
                ],
            ),
            Vec3::new(FRAC_PI_2, 0.0, 0.0),
        ),
        paddle("left_paddle", 0, 24, -4.0, 9.0, 0.0),
        paddle("right_paddle", 40, 24, -4.0, -9.0, PI),
    ]
}

/// The chest the chest forms carry, `y` lower for a raft's.
pub(super) fn chest_parts(y: f32) -> [EntityPart; 3] {
    use std::f32::consts::FRAC_PI_2;
    let chest = |name: &str, offset: Vec3, uv: (i32, i32), size: (f32, f32, f32)| {
        rotated(
            vpart(name, None, offset, vec![vbox(uv, (0.0, 0.0, 0.0), size)]),
            Vec3::new(0.0, -FRAC_PI_2, 0.0),
        )
    };
    [
        chest(
            "chest_bottom",
            Vec3::new(-2.0, y, -6.0),
            (0, 76),
            (12.0, 8.0, 12.0),
        ),
        chest(
            "chest_lid",
            Vec3::new(-2.0, y - 4.0, -6.0),
            (0, 59),
            (12.0, 4.0, 12.0),
        ),
        chest(
            "chest_lock",
            Vec3::new(-1.0, y - 1.0, -1.0),
            (0, 59),
            (2.0, 4.0, 1.0),
        ),
    ]
}

/// The model for a boat `kind` and, for a boat (not a raft), its water patch
/// alone, sharing its part list as overlays do.
pub fn bake_boat(
    kind: pomme_registry::builtin::EntityKind,
) -> (BakedEntityModel, Option<BakedEntityModel>) {
    let raft = crate::entity_model::is_raft(kind);
    let mut parts = if raft { raft_parts() } else { boat_parts() };
    if crate::entity_model::is_chest_boat(kind) {
        parts.extend(chest_parts(if raft { -10.1 } else { -5.0 }));
    }
    let tex_h = if crate::entity_model::is_chest_boat(kind) {
        128
    } else {
        64
    };
    let only = |keep_patch: bool| {
        let parts = parts
            .iter()
            .map(|part| EntityPart {
                cubes: if (part.name == "water_patch") == keep_patch {
                    part.cubes.clone()
                } else {
                    Vec::new()
                },
                ..part.clone()
            })
            .collect();
        bake_model(parts, 128, tex_h)
    };
    (only(false), (!raft).then(|| only(true)))
}

/// JOML `Matrix4f.rotate(Quaternionfc)`: the quaternion's homogeneous form,
/// which, unlike glam's, takes an unnormalized one as it is.
pub fn quat_matrix(q: glam::Quat) -> Mat4 {
    let (x, y, z, w) = (q.x, q.y, q.z, q.w);
    let (w2, x2, y2, z2) = (w * w, x * x, y * y, z * z);
    let (dzw, dxy, dxz, dyw, dyz, dxw) = (
        2.0 * z * w,
        2.0 * x * y,
        2.0 * x * z,
        2.0 * y * w,
        2.0 * y * z,
        2.0 * x * w,
    );
    Mat4::from_cols(
        glam::Vec4::new(w2 + x2 - z2 - y2, dxy + dzw, dxz - dyw, 0.0),
        glam::Vec4::new(dxy - dzw, y2 - z2 + w2 - x2, dyz + dxw, 0.0),
        glam::Vec4::new(dyw + dxz, dyz - dxw, z2 - y2 - x2 + w2, 0.0),
        glam::Vec4::W,
    )
}

/// Vanilla `AbstractBoatRenderer.submit` between its yaw and the model: up
/// 0.375, the hurt wobble and bubble tilt, then `scale(-1, -1, 1)`'s
/// `rotY(90)`, written as `rotY(-90)` ahead of the convention's flip, which
/// boats take without the living models' rebase.
pub fn boat_body_transform(wobble_degrees: f32, bubble_angle: f32, under_water: bool) -> Mat4 {
    use std::f32::consts::FRAC_PI_2;
    let mut m = Mat4::from_translation(Vec3::new(0.0, 0.375, 0.0))
        * Mat4::from_rotation_x(wobble_degrees.to_radians());
    if !under_water && bubble_angle.abs() >= 1.0e-5 {
        // `Quaternionf.setAngleAxis(angle, 1, 0, 1)` leaves the axis
        // unnormalized, so the tilt scales a touch as vanilla's does.
        let half = bubble_angle.to_radians() / 2.0;
        let (s, w) = (half.sin(), half.cos());
        m *= quat_matrix(glam::Quat::from_xyzw(s, 0.0, s, w));
    }
    m * Mat4::from_rotation_y(-FRAC_PI_2)
        * Mat4::from_translation(Vec3::new(0.0, -MODEL_REBASE_Y / 16.0, 0.0))
}
