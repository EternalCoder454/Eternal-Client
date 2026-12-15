// SPDX-License-Identifier: GPL-3.0-or-later
//! Eternal: skip the name tags of entities off screen before their names are
//! formatted. Vanilla extracts a name tag only for an entity that passes
//! `EntityRenderer.shouldRender`: its culling box, grown half a block, in the
//! frustum. A big lobby otherwise formats every player's scoreboard line,
//! team and light each frame, on screen or not.

use glam::DVec3;

use crate::entity::LivingEntity;

/// Extra room on top of vanilla's half block, for animation and for the
/// size changes (scale attribute, poses) the base bounds don't know.
const MARGIN: f32 = 1.0;

/// Whether a sphere around `entity`'s grown box meets the camera-relative
/// `frustum` seen from `camera`: never false where vanilla's box test is true.
pub fn body_in_view(entity: &LivingEntity, camera: DVec3, frustum: &[[f32; 4]; 6]) -> bool {
    let (base_w, base_h) = crate::renderer::pipelines::entity_renderer::entity_bounds(
        entity.entity_type,
        entity.is_baby,
    );
    // `name_tag_height` follows the scale attribute; grow the width with it.
    let h = entity.name_tag_height().max(base_h);
    let w = base_w * (h / base_h.max(0.01));
    let radius = 0.5 * (2.0 * w * w + h * h).sqrt() + 0.5 + MARGIN;
    let mut q = (*entity.position - camera).as_vec3();
    q.y += h * 0.5;
    frustum
        .iter()
        .all(|pl| pl[0] * q.x + pl[1] * q.y + pl[2] * q.z + pl[3] >= -radius)
}
