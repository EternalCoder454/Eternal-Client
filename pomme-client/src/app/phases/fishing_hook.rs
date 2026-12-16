//! Eternal: vanilla `FishingHookRenderer`, which Pomme left out: the hook as
//! a camera-facing sprite, and its line, 16 black segments sagging from the
//! hook's top to the rod in its owner's hand.

use eternal_models::entity_model::pack_normal;
use eternal_render::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};
use eternal_terrain::chunk::block_lighter::LightLevels;
use glam::{DVec3, Mat3, Mat4, Vec3};

use super::non_living::Frame;

/// `FishingHookRenderer`'s line segments.
const SEGMENTS: u32 = 16;
/// An opaque texel of the hook texture, for the line's black.
const LINE_UV: [f32; 2] = [4.5 / 8.0, 5.5 / 8.0];

/// Eternal: the first-person part of `getPlayerHandPos`: from the eye to the
/// rod, a point on the near plane (`side * 0.525`, `-0.1`) scaled by
/// `960 / fov`, then turned by the swing `f` (`yRot(f * 0.5)`,
/// `xRot(-f * 0.7)`). `fov_deg` is the FOV option.
pub(super) fn first_person_rod_offset(
    orientation: Mat3,
    fov_deg: f32,
    aspect: f32,
    side: f32,
    swing: f32,
) -> DVec3 {
    let near = 0.05;
    let half_h = near * (fov_deg.to_radians() / 2.0).tan();
    let half_w = half_h * aspect;
    let point = -orientation.z_axis * near
        + orientation.x_axis * (side * 0.525 * half_w)
        + orientation.y_axis * (-0.1 * half_h);
    let point = (point * (960.0 / fov_deg)).as_dvec3();
    // `Vec3.yRot`, then `Vec3.xRot`.
    let (sin, cos) = f64::from(swing * 0.5).sin_cos();
    let point = DVec3::new(
        point.x * cos + point.z * sin,
        point.y,
        point.z * cos - point.x * sin,
    );
    let (sin, cos) = f64::from(-swing * 0.7).sin_cos();
    DVec3::new(
        point.x,
        point.y * cos + point.z * sin,
        point.z * cos - point.y * sin,
    )
}

/// The hook at `relative` (to the frame's anchor) and its line to `tip`.
pub(super) fn push(
    quads: &mut Vec<CustomQuad>,
    frame: &Frame<'_>,
    relative: Vec3,
    tip: DVec3,
    light: LightLevels,
) {
    let orientation = frame.orientation;
    let pose = Mat4::from_translation(relative)
        * Mat4::from_scale(Vec3::splat(0.5))
        * Mat4::from_mat3(orientation);
    let normal = pack_normal(orientation * Vec3::Y);
    let vertex = |x: f32, y: f32, u: f32, v: f32| CustomVertex {
        position: pose
            .transform_point3(Vec3::new(x - 0.5, y - 0.5, 0.0))
            .into(),
        uv: [u, v],
        color: [255; 4],
        normal,
        light: light.lane(),
    };
    quads.push(CustomQuad {
        texture: CustomTexture::FishingHook,
        render: CustomRender::CutoutNoCull,
        corners: [
            vertex(0.0, 0.0, 0.0, 1.0),
            vertex(1.0, 0.0, 1.0, 1.0),
            vertex(1.0, 1.0, 1.0, 0.0),
            vertex(0.0, 1.0, 0.0, 0.0),
        ],
    });

    // `lineOriginOffset`: the hand from a quarter block over the hook.
    let hook = frame.anchor + relative.as_dvec3();
    let offset = (tip - (hook + DVec3::new(0.0, 0.25, 0.0))).as_vec3();
    // `stringVertex`.
    let point = |t: f32| {
        relative
            + Vec3::new(
                offset.x * t,
                offset.y * (t * t + t) * 0.5 + 0.25,
                offset.z * t,
            )
    };
    // The anchor-relative camera, which each segment turns to face.
    let eye = (frame.camera - frame.anchor).as_vec3();
    for k in 0..SEGMENTS {
        let (a, b) = (
            point(k as f32 / SEGMENTS as f32),
            point((k + 1) as f32 / SEGMENTS as f32),
        );
        if let Some(quad) = line_segment(a, b, eye, light) {
            quads.push(quad);
        }
    }
}

/// A segment as a ribbon facing `eye`, about two pixels wide at a normal
/// field of view, as vanilla's `lines` draw.
fn line_segment(a: Vec3, b: Vec3, eye: Vec3, light: LightLevels) -> Option<CustomQuad> {
    let along = b - a;
    let view = (a + b) * 0.5 - eye;
    let half = 0.0012 * view.length().max(0.5);
    let side = along.cross(view).try_normalize()? * half;
    let normal = pack_normal(Vec3::Y);
    let vertex = |p: Vec3| CustomVertex {
        position: p.into(),
        uv: LINE_UV,
        color: [0, 0, 0, 255],
        normal,
        light: light.lane(),
    };
    Some(CustomQuad {
        texture: CustomTexture::FishingHook,
        render: CustomRender::CutoutNoCull,
        corners: [
            vertex(a - side),
            vertex(b - side),
            vertex(b + side),
            vertex(a + side),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At rest the rod is ahead of the eye, beside it and below it; a swing
    /// turns it, and the FOV option alone sets how far ahead.
    #[test]
    fn the_rod_is_ahead_and_a_swing_moves_it() {
        // Looking down -Z, the camera's own axes.
        let view = Mat3::IDENTITY;
        let rest = first_person_rod_offset(view, 70.0, 16.0 / 9.0, 1.0, 0.0);
        assert!(rest.z < -0.5 && rest.y < 0.0 && rest.x.abs() > 0.0);
        let swung = first_person_rod_offset(view, 70.0, 16.0 / 9.0, 1.0, 1.0);
        assert!((swung - rest).length() > 0.1);
        // A turn keeps the distance.
        assert!((swung.length() - rest.length()).abs() < 1e-6);
        // A wider FOV option pulls it closer.
        let wide = first_person_rod_offset(view, 110.0, 16.0 / 9.0, 1.0, 0.0);
        assert!(wide.length() < rest.length());
    }
}
