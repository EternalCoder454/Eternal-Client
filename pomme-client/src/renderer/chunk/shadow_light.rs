//! Eternal: which way a shader pack's shadow view looks from.

use glam::{Mat4, Vec3};

/// The world direction from the scene towards the light, recovered from
/// the shadow view's projection times model-view (`ShadowMatrices`): an
/// orthographic box whose depth runs the OpenGL way, so a step towards the
/// light is a step to smaller clip z. `None` if the matrix can't be undone.
pub fn toward_light(view_projection: Mat4) -> Option<Vec3> {
    let inverse = view_projection.inverse();
    let away = inverse.transform_vector3(Vec3::Z);
    // Clip z grows away from the light, so the light lies the other way.
    (-away).try_normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noon_sun_is_overhead() {
        let model_view = Mat4::from_rotation_x(90f32.to_radians())
            * Mat4::from_rotation_z((-360.0f32 * 0.0).to_radians());
        let projection =
            glam::camera::rh::proj::opengl::orthographic(-64.0, 64.0, -64.0, 64.0, -100.05, 156.0);
        let up = toward_light(projection * model_view).unwrap();
        assert!((up - model_view.inverse().transform_vector3(Vec3::Z)).length() < 1e-4);
        assert!((up - Vec3::Y).length() < 1e-4);
    }
}
