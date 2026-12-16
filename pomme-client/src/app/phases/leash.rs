//! Eternal: vanilla's leash (`EntityRenderer.renderLeash`): a ribbon of 24
//! segments with alternating shades, running from a leashed mob to its
//! holder, lit by the light at either end.

use eternal_game::entity::dimensions::EntityDimensions;
use eternal_models::entity_model::pack_normal;
use eternal_render::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};
use eternal_terrain::chunk::block_lighter::LightLevels;
use glam::{DVec3, Vec3};
use pomme_registry::builtin::EntityKind;

use crate::app::phases::in_game::GameState;

const SEGMENTS: u32 = 24;
/// A light grey opaque texel of the fishing hook texture, which carries the
/// colour.
const SOLID_UV: [f32; 2] = [3.5 / 8.0, 1.5 / 8.0];
/// That texel's grey, 211/255, which the vertex colours make up for.
const TEXEL: f32 = 211.0 / 255.0;
const HALF_WIDTH: f32 = 0.025;

/// One pair of the triangle strip at `index`: `LeashFeature.addVertexPair`.
fn vertex_pair(
    delta: Vec3,
    offsets: (f32, f32),
    side: (f32, f32),
    index: u32,
    backwards: bool,
) -> ([f32; 3], [f32; 3], f32, f32) {
    let progress = index as f32 / SEGMENTS as f32;
    let mul = if index % 2 == u32::from(backwards) {
        0.7
    } else {
        1.0
    };
    let p = delta * progress;
    let (start, end) = offsets;
    (
        [p.x - side.0, p.y + end, p.z + side.1],
        [p.x + side.0, p.y + start - end, p.z - side.1],
        mul,
        progress,
    )
}

/// The leash from `start` to `end` (both relative to the frame's anchor).
pub fn leash_quads(
    start: Vec3,
    end: Vec3,
    start_light: LightLevels,
    end_light: LightLevels,
) -> Vec<CustomQuad> {
    let delta = end - start;
    let horizontal = (delta.x * delta.x + delta.z * delta.z).sqrt();
    if horizontal < 1e-6 {
        return Vec::new();
    }
    // `Mth.invSqrt(dx² + dz²) * 0.025 / 2`.
    let factor = 0.025 / 2.0 / horizontal;
    let side = (delta.z * factor, delta.x * factor);
    let mut pairs = Vec::with_capacity(2 * SEGMENTS as usize + 2);
    for i in 0..=SEGMENTS {
        pairs.push(vertex_pair(delta, (HALF_WIDTH, HALF_WIDTH), side, i, false));
    }
    for i in (0..=SEGMENTS).rev() {
        pairs.push(vertex_pair(delta, (0.0, HALF_WIDTH), side, i, true));
    }
    let lerp =
        |a: u8, b: u8, t: f32| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).floor() as u8;
    let normal = pack_normal(Vec3::Y);
    let vertex = |p: [f32; 3], mul: f32, progress: f32| CustomVertex {
        position: (start + Vec3::from_array(p)).to_array(),
        uv: SOLID_UV,
        color: [
            (0.5 * mul / TEXEL * 255.0) as u8,
            (0.4 * mul / TEXEL * 255.0) as u8,
            (0.3 * mul / TEXEL * 255.0) as u8,
            255,
        ],
        normal,
        light: LightLevels::new(
            lerp(start_light.sky(), end_light.sky(), progress),
            lerp(start_light.block(), end_light.block(), progress),
        )
        .lane(),
    };
    pairs
        .windows(2)
        .map(|w| {
            let ((a0, b0, m0, t0), (a1, b1, m1, t1)) = (w[0], w[1]);
            CustomQuad {
                texture: CustomTexture::FishingHook,
                render: CustomRender::CutoutNoCull,
                corners: [
                    vertex(a0, m0, t0),
                    vertex(b0, m0, t0),
                    vertex(b1, m1, t1),
                    vertex(a1, m1, t1),
                ],
            }
        })
        .collect()
}

/// Where a leash holds on `entity` (`getLeashOffset`: the eye height and
/// 0.4 widths ahead, turned with the body).
fn hold_point(kind: EntityKind, pos: DVec3, y_rot_deg: f32) -> DVec3 {
    let forward = f64::from(EntityDimensions::of(kind).width * 0.4);
    // `Vec3(0, 0, forward).yRot(-yRot)`.
    let (sin, cos) = f64::from(-y_rot_deg).to_radians().sin_cos();
    pos + DVec3::new(
        forward * sin,
        f64::from(EntityDimensions::eye_height(kind)),
        forward * cos,
    )
}

/// Every leash `game` knows of, as quads relative to `anchor`.
pub fn push_all(
    quads: &mut Vec<CustomQuad>,
    game: &GameState,
    anchor: DVec3,
    partial: f32,
    light: &dyn Fn(EntityKind, DVec3) -> LightLevels,
) {
    for (&mob, &holder) in &game.server.leashes {
        let Some((kind, pos, yaw)) = position_of(game, mob, partial) else {
            continue;
        };
        let Some((holder_kind, holder_pos, holder_yaw)) = position_of(game, holder, partial) else {
            continue;
        };
        let start = hold_point(kind, pos, yaw);
        // `LeashFenceKnotEntity.getRopeHoldPosition`: 0.2 above its centre.
        let end = if holder_kind == EntityKind::LeashKnot {
            // `recalculateBoundingBox` centres it on its block, 0.375 up.
            DVec3::new(
                holder_pos.x.floor() + 0.5,
                holder_pos.y.floor() + 0.375 + 0.2,
                holder_pos.z.floor() + 0.5,
            )
        } else {
            hold_point(holder_kind, holder_pos, holder_yaw)
        };
        quads.extend(leash_quads(
            (start - anchor).as_vec3(),
            (end - anchor).as_vec3(),
            light(kind, start),
            light(holder_kind, end),
        ));
    }
}

/// An entity's kind, interpolated feet position and body yaw.
fn position_of(game: &GameState, id: i32, partial: f32) -> Option<(EntityKind, DVec3, f32)> {
    if id == game.player.entity_id {
        return Some((
            EntityKind::Player,
            *game
                .player
                .prev_position
                .lerp(game.player.position, f64::from(partial)),
            game.player.look_dir.y_rot_deg(),
        ));
    }
    if let Some(e) = game.entity_store.living.get(&id) {
        let pos = e.prev_position.lerp(e.position, f64::from(partial));
        let yaw = e.prev_body_y_rot_deg + (e.body_y_rot_deg - e.prev_body_y_rot_deg) * partial;
        return Some((e.entity_type, *pos, yaw));
    }
    if let Some(e) = game.non_living_store.get(id) {
        let pos = e.prev_position.lerp(e.position, f64::from(partial));
        return Some((e.kind, *pos, e.y_rot));
    }
    // Entities no store tracks, such as the fence knot.
    let kind = *game.entity_kinds.get(&id)?;
    Some((kind, **game.entity_positions.get(&id)?, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leash_is_a_strip_of_alternating_shades() {
        let quads = leash_quads(
            Vec3::ZERO,
            Vec3::new(3.0, 0.5, 1.0),
            LightLevels::new(15, 0),
            LightLevels::new(3, 12),
        );
        // 25 pairs forward, 25 back: 49 quads between them, plus the cap.
        assert_eq!(quads.len(), 2 * (SEGMENTS as usize + 1) - 1);
        let shade = |q: &CustomQuad| q.corners[0].color[0];
        assert_ne!(shade(&quads[0]), shade(&quads[1]));
        assert_eq!(shade(&quads[0]), shade(&quads[2]));
        // Light fades from one end to the other.
        assert_eq!(quads[0].corners[0].light, LightLevels::new(15, 0).lane());
        // The forward pass ends at the holder.
        let far = &quads[SEGMENTS as usize - 1];
        assert_eq!(far.corners[2].light, LightLevels::new(3, 12).lane());
    }

    #[test]
    fn a_vertical_leash_has_no_direction_and_draws_nothing() {
        assert!(
            leash_quads(
                Vec3::ZERO,
                Vec3::Y,
                LightLevels::FULL_BRIGHT,
                LightLevels::FULL_BRIGHT
            )
            .is_empty()
        );
    }
}
