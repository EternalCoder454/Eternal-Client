//! Eternal: where the block entities the client never drew stand and how
//! they move, for the kept lists (`world::block_entity_render`): placed
//! skulls, the bell, the lectern's and the enchanting table's book, and the
//! conduit. Poses are those of 26.4's `SkullBlockRenderer`, `BellRenderer`,
//! `LecternRenderer`, `EnchantTableRenderer` and `ConduitRenderer`.

use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use eternal_core::util::mth_sin;
use eternal_game::world::block_entity::StoredBlockEntity;
use eternal_game::world::block_entity_client::{ClientState, skull_kind};
use eternal_models::block_entity_model_more::{WIND_FRAME_HEIGHT, WIND_FRAMES, conduit_part};
use eternal_render::renderer::pipelines::block_entity::{BlockEntityRenderInfo, Pose};
use eternal_world::block::PropMap;
use eternal_world::block::entity_kinds::SkullKind;
use glam::{Mat4, Vec3};
use pomme_registry::builtin::BlockEntityKind;

use crate::world::block_entity_render::FrameInput;

/// What moves a block entity beyond what its kept item holds.
#[derive(Clone, Copy)]
pub enum More {
    /// A dragon or piglin head, whose animation runs while it is powered.
    AnimatedSkull,
    Bell,
    EnchantingTable,
    Conduit,
}

/// What [`prepare`] makes of a block entity.
pub enum Prepared {
    /// Not one of these.
    Other,
    /// One of these that draws nothing now: a lectern without its book, a
    /// campfire (its items draw as items).
    Nothing,
    Draw(Box<Draw>),
}

/// How a block entity of these kinds is placed, as built.
pub struct Draw {
    pub more: Option<More>,
    pub placement: Option<(u32, Mat4)>,
    pub variant: u32,
    pub skin: Option<Arc<[String]>>,
    pub pose: Pose,
    /// A lectern book's dye; white otherwise.
    pub tint: [f32; 4],
}

impl Draw {
    fn still(variant: u32, placement: Option<(u32, Mat4)>) -> Self {
        Self {
            more: None,
            placement,
            variant,
            skin: None,
            pose: Pose::Rest,
            tint: [1.0; 4],
        }
    }
}

/// A `Direction`'s horizontal step and `toYRot`, by name.
fn horizontal(name: &str) -> Option<(f32, f32, f32)> {
    match name {
        "south" => Some((0.0, 1.0, 0.0)),
        "west" => Some((-1.0, 0.0, 90.0)),
        "north" => Some((0.0, -1.0, 180.0)),
        "east" => Some((1.0, 0.0, 270.0)),
        _ => None,
    }
}

/// `SkullBlockRenderer.TRANSFORMATIONS`: a floor head turned in sixteenths
/// of a circle, or a wall head moved out from the wall by a quarter block.
fn skull_transformation(wall: bool, props: &PropMap) -> Mat4 {
    let flip = Mat4::from_scale(Vec3::new(-1.0, -1.0, 1.0));
    if wall {
        let (step_x, step_z, y_rot) =
            horizontal(props.get("facing").unwrap_or("north")).unwrap_or((0.0, -1.0, 180.0));
        Mat4::from_translation(Vec3::new(0.5 - step_x * 0.25, 0.25, 0.5 - step_z * 0.25))
            * Mat4::from_rotation_y(-(y_rot + 180.0).to_radians())
            * flip
    } else {
        // `RotationSegment.convertToDegrees`.
        let rotation: i32 = props
            .get("rotation")
            .and_then(|rotation| rotation.parse().ok())
            .unwrap_or(0);
        Mat4::from_translation(Vec3::new(0.5, 0.0, 0.5))
            * Mat4::from_rotation_y(-(rotation as f32 * 22.5).to_radians())
            * flip
    }
}

/// `LecternRenderer.submit`'s pose for the book on a lectern facing `facing`.
fn lectern_transformation(facing: &str) -> Mat4 {
    // `facing.getClockWise().toYRot()`.
    let clockwise = match facing {
        "north" => "east",
        "east" => "south",
        "south" => "west",
        _ => "north",
    };
    let y_rot = horizontal(clockwise).map_or(0.0, |(_, _, y_rot)| y_rot);
    Mat4::from_translation(Vec3::new(0.5, 1.0625, 0.5))
        * Mat4::from_rotation_y((-y_rot).to_radians())
        * Mat4::from_rotation_z(67.5f32.to_radians())
        * Mat4::from_translation(Vec3::new(0.0, -0.125, 0.0))
}

/// `BookModel.State.forAnimation`'s openness.
fn book_openness(time: f32, open: f32) -> f32 {
    (mth_sin(time * 0.02) * 0.1 + 1.25) * open
}

/// Eternal: places `entity`, a block `id` with `props`, if it is one of the
/// kinds drawn here.
pub fn prepare(entity: &StoredBlockEntity, id: &str, props: &PropMap) -> Prepared {
    let draw = |draw: Draw| Prepared::Draw(Box::new(draw));
    match entity.kind {
        BlockEntityKind::Skull => {
            let Some((kind, wall)) = skull_kind(id) else {
                return Prepared::Nothing;
            };
            let index = SkullKind::ALL.iter().position(|&k| k == kind).unwrap_or(0) as u32;
            let mut skull = Draw::still(index, Some((index, skull_transformation(wall, props))));
            if matches!(kind, SkullKind::Dragon | SkullKind::Piglin) {
                skull.more = Some(More::AnimatedSkull);
            }
            if kind == SkullKind::Player
                && let ClientState::Skull(client) = &entity.client
                && let Some(profile) = &client.profile
            {
                skull.skin = Some(profile.skin_keys().collect());
            }
            draw(skull)
        }
        BlockEntityKind::Bell => draw(Draw {
            more: Some(More::Bell),
            ..Draw::still(0, None)
        }),
        BlockEntityKind::EnchantingTable => draw(Draw {
            more: Some(More::EnchantingTable),
            ..Draw::still(0, None)
        }),
        BlockEntityKind::Lectern => {
            if props.get("has_book") != Some("true") {
                return Prepared::Nothing;
            }
            // `BOOK_STATE`: `forAnimation(0, 0.1, 0.9, 1.2)`.
            let open = book_openness(0.0, 1.2);
            draw(Draw {
                pose: Pose::Book {
                    open,
                    flip1: 0.1,
                    flip2: 0.9,
                },
                // Eternal: the book's `dyed_color`, once the client knows it.
                tint: crate::ui::book_tooltip::lectern_tint(entity),
                ..Draw::still(
                    0,
                    Some((
                        0,
                        lectern_transformation(props.get("facing").unwrap_or("north")),
                    )),
                )
            })
        }
        BlockEntityKind::Conduit => draw(Draw {
            more: Some(More::Conduit),
            ..Draw::still(0, None)
        }),
        // Its items draw as items (`app::phases::campfire_items`).
        BlockEntityKind::Campfire => Prepared::Nothing,
        _ => Prepared::Other,
    }
}

fn frac(x: f32) -> f32 {
    x - x.floor()
}

impl More {
    /// Pushes this frame's infos for the item `base` was built as.
    pub fn push_frame(
        self,
        base: &BlockEntityRenderInfo,
        input: &FrameInput<'_>,
        out: &mut Vec<BlockEntityRenderInfo>,
    ) {
        let state = input
            .chunks
            .block_entities
            .get(&base.pos)
            .map(|entity| &entity.client);
        let mut info = base.clone();
        match (self, state) {
            (Self::AnimatedSkull, Some(ClientState::Skull(skull))) if skull.moves() => {
                info.pose = Pose::Skull(skull.animation(input.partial_tick));
            }
            (Self::Bell, Some(ClientState::Bell(bell))) => {
                if let Some((ticks, direction)) = bell.render(input.partial_tick) {
                    // `BellModel.setupAnim`; directions by `get3DDataValue`.
                    let swing = mth_sin(ticks / PI) / (4.0 + ticks / 3.0);
                    info.pose = match direction {
                        2 => Pose::Bell(-swing, 0.0),
                        3 => Pose::Bell(swing, 0.0),
                        5 => Pose::Bell(0.0, -swing),
                        4 => Pose::Bell(0.0, swing),
                        _ => Pose::Rest,
                    };
                }
            }
            (Self::EnchantingTable, Some(ClientState::Book(book))) => {
                let book = book.render(input.partial_tick);
                let flip1 = frac(book.flip + 0.25) * 1.6 - 0.3;
                let flip2 = frac(book.flip + 0.75) * 1.6 - 0.3;
                info.pose = Pose::Book {
                    open: book_openness(book.time, book.open),
                    flip1: flip1.clamp(0.0, 1.0),
                    flip2: flip2.clamp(0.0, 1.0),
                };
                info.placement = Some((
                    0,
                    Mat4::from_translation(Vec3::new(0.5, 0.75, 0.5))
                        * Mat4::from_translation(Vec3::new(
                            0.0,
                            0.1 + mth_sin(book.time * 0.1) * 0.01,
                            0.0,
                        ))
                        * Mat4::from_rotation_y(-book.y_rot)
                        * Mat4::from_rotation_z(80.0f32.to_radians()),
                ));
            }
            (Self::Conduit, Some(ClientState::Conduit(conduit))) => {
                conduit_infos(&info, conduit, input, out);
                return;
            }
            _ => {}
        }
        out.push(info);
    }
}

/// `ConduitRenderer.submit`: the shell while it is shut, else the cage, the
/// wind twice and the eye.
fn conduit_infos(
    base: &BlockEntityRenderInfo,
    conduit: &eternal_game::world::block_entity_client::ConduitClient,
    input: &FrameInput<'_>,
    out: &mut Vec<BlockEntityRenderInfo>,
) {
    let part = |model: u32, placement: Mat4, uv_v: f32| {
        let mut info = base.clone();
        info.variant = model;
        info.placement = Some((model, placement));
        info.uv_v = uv_v;
        info
    };
    let centre = Mat4::from_translation(Vec3::splat(0.5));
    if !conduit.active {
        // Its leftover turn, in degrees as vanilla passes it.
        let turn = conduit.active_rotation(0.0);
        out.push(part(
            conduit_part::SHELL,
            centre * Mat4::from_rotation_y(turn.to_radians()),
            0.0,
        ));
        return;
    }
    let rotation = conduit.active_rotation(input.partial_tick);
    let anim_time = conduit.tick_count as f32 + input.partial_tick;
    let bob = mth_sin(anim_time * 0.1) / 2.0 + 0.5;
    let bob = bob * bob + bob;
    let lifted = Mat4::from_translation(Vec3::new(0.5, 0.3 + bob * 0.2, 0.5));
    out.push(part(
        conduit_part::CAGE,
        lifted * Mat4::from_axis_angle(Vec3::new(0.5, 1.0, 0.5).normalize(), rotation),
        0.0,
    ));
    let phase = (conduit.tick_count / 66) % 3;
    let (wind, turn) = match phase {
        1 => (
            conduit_part::WIND_VERTICAL,
            Mat4::from_rotation_x(FRAC_PI_2),
        ),
        2 => (conduit_part::WIND, Mat4::from_rotation_z(FRAC_PI_2)),
        _ => (conduit_part::WIND, Mat4::IDENTITY),
    };
    // The strips advance a frame every three ticks.
    let frame = (input
        .game_time
        .div_euclid(3)
        .rem_euclid(i64::from(WIND_FRAMES))) as f32;
    let uv_v = frame * WIND_FRAME_HEIGHT as f32 / (WIND_FRAME_HEIGHT * WIND_FRAMES) as f32;
    out.push(part(wind, centre * turn, uv_v));
    out.push(part(
        wind,
        centre
            * Mat4::from_scale(Vec3::splat(0.875))
            * Mat4::from_rotation_x(PI)
            * Mat4::from_rotation_z(PI),
        uv_v,
    ));
    out.push(part(
        if conduit.hunting {
            conduit_part::OPEN_EYE
        } else {
            conduit_part::CLOSED_EYE
        },
        lifted
            * Mat4::from_scale(Vec3::splat(0.5))
            * Mat4::from_mat3(input.camera_orientation)
            * Mat4::from_rotation_z(PI)
            * Mat4::from_rotation_y(PI)
            * Mat4::from_scale(Vec3::splat(1.333_333_4)),
        0.0,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&'static str, &'static str)]) -> PropMap {
        PropMap::from_pairs(pairs.to_vec())
    }

    #[test]
    fn a_floor_head_stands_on_the_block_and_turns_in_sixteenths() {
        let at =
            |rotation: &'static str| skull_transformation(false, &props(&[("rotation", rotation)]));
        // The head's foot, at the middle of the block's floor.
        assert!(
            at("0")
                .transform_point3(Vec3::ZERO)
                .abs_diff_eq(Vec3::new(0.5, 0.0, 0.5), 1e-6)
        );
        // Its front, which looks toward -Z unturned, looks toward +Z at 8.
        let front = |m: Mat4| m.transform_vector3(Vec3::NEG_Z);
        assert!(front(at("0")).abs_diff_eq(Vec3::NEG_Z, 1e-6));
        assert!(front(at("8")).abs_diff_eq(Vec3::Z, 1e-5));
        // The model's y points down, so its top comes out upward.
        let top = at("0").transform_point3(Vec3::new(0.0, -0.5, 0.0));
        assert!(top.y > 0.4);
    }

    #[test]
    fn a_wall_head_sits_a_quarter_out_from_its_wall() {
        let m = skull_transformation(true, &props(&[("facing", "north")]));
        // Facing north it hangs on the block to its south.
        assert!(
            m.transform_point3(Vec3::ZERO)
                .abs_diff_eq(Vec3::new(0.5, 0.25, 0.75), 1e-6)
        );
        let east = skull_transformation(true, &props(&[("facing", "east")]));
        assert!(
            east.transform_point3(Vec3::ZERO)
                .abs_diff_eq(Vec3::new(0.25, 0.25, 0.5), 1e-6)
        );
        // Its front looks the way the block faces.
        assert!(
            m.transform_vector3(Vec3::NEG_Z)
                .abs_diff_eq(Vec3::NEG_Z, 1e-5)
        );
        assert!(
            east.transform_vector3(Vec3::NEG_Z)
                .abs_diff_eq(Vec3::X, 1e-5)
        );
    }

    #[test]
    fn a_lecterns_book_turns_a_quarter_from_its_facing() {
        let north = lectern_transformation("north");
        let south = lectern_transformation("south");
        let at = |m: Mat4| m.transform_point3(Vec3::new(0.5, 0.0, 0.0));
        assert!((at(north) - at(south)).length() > 0.5, "opposite ways");
    }

    #[test]
    fn a_books_openness_follows_its_clock() {
        assert_eq!(book_openness(0.0, 1.2), 1.5);
        assert_eq!(book_openness(123.0, 0.0), 0.0);
    }
}
