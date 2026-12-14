//! Eternal: what the beam, frame and weather culls ask of the view: the
//! frustum, and the occlusion walk's sections. Our own take on the More
//! Culling mod's ideas.

use glam::DVec3;

use crate::position::BlockPos;
use crate::renderer::Renderer;
use crate::renderer::chunk::occlusion_graph::aabb_in_frustum;

/// Half the width of the widest beam, plus a pad for its glow and turn.
const BEAM_HALF_WIDTH: f64 = 0.25;

/// Whether the part of the beam of the block at `pos` from `heights.0` to
/// `heights.1` blocks above it can be seen: its box is in the frustum and
/// the occlusion walk reaches a section it touches.
pub fn beam_segment_visible(
    renderer: &Renderer,
    pos: &BlockPos,
    heights: (i32, i32),
    eye: DVec3,
    min_section_y: i32,
) -> bool {
    let centre = DVec3::new(f64::from(pos.x) + 0.5, 0.0, f64::from(pos.z) + 0.5);
    let y = f64::from(pos.y);
    let lo = centre + DVec3::new(-BEAM_HALF_WIDTH, y + f64::from(heights.0), -BEAM_HALF_WIDTH);
    let hi = centre + DVec3::new(BEAM_HALF_WIDTH, y + f64::from(heights.1), BEAM_HALF_WIDTH);
    box_visible(renderer, lo, hi, eye, min_section_y)
}

/// Whether the world box `lo..hi` is in the frustum and not hidden by the
/// occlusion walk (a block of pad to every side).
pub fn box_visible(
    renderer: &Renderer,
    lo: DVec3,
    hi: DVec3,
    eye: DVec3,
    min_section_y: i32,
) -> bool {
    let relative = |at: DVec3| -> [f32; 3] { (at - eye).as_vec3().to_array() };
    aabb_in_frustum(&relative(lo), &relative(hi), &renderer.frustum_planes())
        && !renderer.box_occluded(lo - DVec3::ONE, hi + DVec3::ONE, min_section_y)
}

/// Whether a camera at `camera` is in front of the plane through `point`
/// facing `normal`, by more than `margin` blocks.
pub fn in_front_of(camera: DVec3, point: DVec3, normal: DVec3, margin: f64) -> bool {
    (camera - point).dot(normal) > margin
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plane_test_takes_the_side_it_faces() {
        let (point, normal) = (DVec3::ZERO, DVec3::Z);
        assert!(in_front_of(DVec3::new(0.0, 0.0, 2.0), point, normal, 0.0));
        assert!(!in_front_of(DVec3::new(0.0, 0.0, -2.0), point, normal, 0.0));
        // Right at the plane is not in front.
        assert!(!in_front_of(DVec3::new(5.0, 5.0, 0.0), point, normal, 0.0));
    }
}
