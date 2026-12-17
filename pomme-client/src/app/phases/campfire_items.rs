//! Eternal: the items on a campfire's grill, which the client never drew:
//! vanilla's `CampfireRenderer`, with the item renderer a framed item uses.

use eternal_bake::item_model::DisplayContext;
use eternal_game::world::block::block_registry::BlockRegistry;
use eternal_game::world::block_entity_client::ClientState;
use eternal_game::world::chunk::{ChunkStore, WorldLight};
use eternal_render::renderer::Renderer;
use eternal_render::renderer::pipelines::entity_renderer::NO_OVERLAY;
use eternal_render::renderer::pipelines::item_entity::ItemRenderInfo;
use eternal_terrain::chunk::block_lighter;
use glam::{DVec3, Mat4, Vec3};

/// `BlockEntityRenderer.getViewDistance`.
const VIEW_DISTANCE: f64 = 64.0;

/// A horizontal direction's `get2DDataValue`, by name.
fn data_2d(facing: &str) -> i32 {
    match facing {
        "south" => 0,
        "west" => 1,
        "north" => 2,
        "east" => 3,
        _ => 0,
    }
}

/// `CampfireRenderer.submit`'s pose for the item in `slot` of a campfire
/// facing `facing`, from the block's corner to the item model's origin
/// (before its `FIXED` display transform).
pub fn item_pose(facing: &str, slot: usize) -> Mat4 {
    // `Direction.from2DDataValue((slot + facing.get2DDataValue()) %
    // 4).toYRot()`.
    let y_rot = ((slot as i32 + data_2d(facing)) % 4) as f32 * 90.0;
    Mat4::from_translation(Vec3::new(0.5, 0.449_218_75, 0.5))
        * Mat4::from_rotation_y((-y_rot).to_radians())
        * Mat4::from_rotation_x(90.0f32.to_radians())
        * Mat4::from_translation(Vec3::new(-0.3125, -0.3125, 0.0))
        * Mat4::from_scale(Vec3::splat(0.375))
}

pub fn campfire_item_render_infos(
    chunks: &ChunkStore,
    blocks: &BlockRegistry,
    world_light: &WorldLight,
    renderer: &mut Renderer,
    eye: DVec3,
    anchor: DVec3,
) -> Vec<ItemRenderInfo> {
    let mut infos = Vec::new();
    for (pos, entity) in chunks.block_entities.near_kinds(
        eye,
        VIEW_DISTANCE,
        eternal_game::world::block_entity::kind_bit(
            pomme_registry::builtin::BlockEntityKind::Campfire,
        ),
    ) {
        let ClientState::Campfire(items) = &entity.client else {
            continue;
        };
        if items.iter().all(Option::is_none)
            || pos.center().distance_squared(eye) >= VIEW_DISTANCE * VIEW_DISTANCE
        {
            continue;
        }
        let state = chunks.get_block_state(pos.x, pos.y, pos.z);
        let data = blocks.block_state_data(state);
        if !matches!(data.id(), "campfire" | "soul_campfire") {
            continue;
        }
        let facing = data.properties().get("facing").unwrap_or("north");
        let origin = Mat4::from_translation((pos.corner() - anchor).as_vec3());
        let light = block_lighter::light_coords(world_light, [pos.x, pos.y, pos.z]);
        for (slot, stack) in items.iter().enumerate() {
            let Some(stack) = stack else { continue };
            let Some((model, tints, fixed)) =
                renderer.item_context_draw(stack, DisplayContext::Fixed)
            else {
                continue;
            };
            infos.push(ItemRenderInfo {
                item_name: model,
                outline_color: None,
                tints,
                model_matrix: origin * item_pose(facing, slot) * fixed,
                light,
                overlay: NO_OVERLAY,
                glint: eternal_render::renderer::pipelines::item_glint::has_foil(stack),
            });
        }
    }
    infos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_slot_turns_a_quarter_further_round() {
        let at = |slot| item_pose("south", slot).transform_point3(Vec3::ZERO);
        let points: Vec<Vec3> = (0..4).map(at).collect();
        // All four sit 0.3125 * 0.375... off the grill's centre, one per side.
        let centre = Vec3::new(0.5, 0.449_218_75, 0.5);
        let distances: Vec<f32> = points.iter().map(|p| p.distance(centre)).collect();
        assert!(distances.iter().all(|d| (d - distances[0]).abs() < 1e-5));
        for i in 0..4 {
            for j in i + 1..4 {
                assert!(points[i].distance(points[j]) > 0.1, "{i} and {j} apart");
            }
        }
    }

    #[test]
    fn the_facing_only_rotates_which_slot_is_where() {
        let slot0_east = item_pose("east", 0).transform_point3(Vec3::ZERO);
        let slot1_north = item_pose("north", 1).transform_point3(Vec3::ZERO);
        assert!(
            slot0_east.abs_diff_eq(slot1_north, 1e-5),
            "facing + slot mod 4"
        );
        assert!(item_pose("south", 4).abs_diff_eq(item_pose("south", 0), 1e-5));
    }
}
