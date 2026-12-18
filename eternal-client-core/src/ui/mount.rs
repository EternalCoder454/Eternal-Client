//! Eternal: the mount inventory (vanilla `HorseInventoryScreen` and
//! `NautilusInventoryScreen` over `AbstractMountInventoryScreen`): the saddle
//! and body armor slots, the chest's `columns` by three slots, the entity's
//! portrait, then the player's inventory.

use std::time::Instant;

use eternal_game::player::menu_click::ContainerKind;
use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use pomme_item::ItemStack;
use pomme_registry::builtin::EntityKind;

use super::container::{
    ContainerInput, ContainerResult, DragState, SlotCtx, gesture_result, push_cursor_stack,
    push_panel,
};

/// The saddle slot's and body slot's menu indices.
const SADDLE: u16 = 0;
const ARMOR: u16 = 1;
/// `AbstractMountInventoryScreen`'s portrait box, in panel units.
pub const PORTRAIT_BOX: [f32; 4] = [26.0, 18.0, 78.0, 70.0];

/// Which family a mount screen draws as.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MountStyle {
    Horse,
    Llama,
    Nautilus,
}

impl MountStyle {
    pub fn of(entity: EntityKind) -> Self {
        match entity {
            EntityKind::Llama | EntityKind::TraderLlama => Self::Llama,
            EntityKind::Nautilus | EntityKind::ZombieNautilus => Self::Nautilus,
            _ => Self::Horse,
        }
    }
}

/// `HorseInventoryScreen.shouldRenderSaddleSlot` (`CAN_EQUIP_SADDLE`) and
/// `NautilusInventoryScreen`'s: whether the saddle slot shows.
pub fn saddle_slot_active(entity: EntityKind) -> bool {
    matches!(
        entity,
        EntityKind::Horse
            | EntityKind::SkeletonHorse
            | EntityKind::ZombieHorse
            | EntityKind::Donkey
            | EntityKind::Mule
            | EntityKind::Camel
            | EntityKind::CamelHusk
            | EntityKind::Nautilus
            | EntityKind::ZombieNautilus
    )
}

/// Whether the body armor slot shows: horse armor (`CAN_WEAR_HORSE_ARMOR`),
/// a llama's carpet, or a nautilus's armor.
pub fn armor_slot_active(entity: EntityKind) -> bool {
    matches!(
        entity,
        EntityKind::Horse
            | EntityKind::ZombieHorse
            | EntityKind::SkeletonHorse
            | EntityKind::Llama
            | EntityKind::TraderLlama
            | EntityKind::Nautilus
            | EntityKind::ZombieNautilus
    )
}

/// What a mount frame asks for.
pub struct MountFrame {
    pub container: ContainerResult,
    /// The portrait's box `[x, y, w, h]` in framebuffer pixels, and the
    /// panel's GUI scale.
    pub portrait: [f32; 4],
    pub scale: f32,
}

#[allow(clippy::too_many_arguments)]
pub fn build_mount(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    kind: ContainerKind,
    columns: u8,
    entity: EntityKind,
    slots: &[ItemStack],
    title: &str,
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
    gs: f32,
) -> MountFrame {
    let style = MountStyle::of(entity);
    let panel = push_panel(
        elements,
        screen_w,
        screen_h,
        gs,
        166.0,
        if style == MountStyle::Nautilus {
            SpriteId::NautilusBackground
        } else {
            SpriteId::HorseBackground
        },
    );
    panel.label(elements, 8.0, 6.0, title);
    panel.inventory_label(elements, 72.0);
    let saddle = saddle_slot_active(entity);
    let armor = armor_slot_active(entity);
    // `AbstractMountInventoryScreen.extractBackground`: the chest slots'
    // sprite, cut to the columns, then a frame for each active slot.
    if columns > 0 && style != MountStyle::Nautilus {
        let [x, y, w, h] = panel.rect([79.0, 17.0, f32::from(columns) * 18.0, 54.0]);
        elements.push(MenuElement::SubImage {
            x,
            y,
            w,
            h,
            sprite: SpriteId::HorseChestSlots,
            src_rect: [0.0, 0.0, f32::from(columns) / 5.0, 1.0],
            tint: [1.0; 4],
        });
    }
    if saddle {
        panel.image(elements, SpriteId::SlotFrame, 7.0, 17.0, 18.0, 18.0);
    }
    if armor {
        panel.image(elements, SpriteId::SlotFrame, 7.0, 35.0, 18.0, 18.0);
    }

    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    let inventory = 2 + 3 * u16::from(columns);
    ctx.player_rows(slots, inventory, inventory + 27, 84.0);
    if saddle {
        ctx.slot(
            8.0,
            18.0,
            &slots[usize::from(SADDLE)],
            Some(SpriteId::EmptySaddle),
            SADDLE,
        );
    }
    if armor {
        let empty = match style {
            MountStyle::Horse => SpriteId::EmptyHorseArmor,
            MountStyle::Llama => SpriteId::EmptyLlamaArmor,
            MountStyle::Nautilus => SpriteId::EmptyNautilusArmorInventory,
        };
        ctx.slot(8.0, 36.0, &slots[usize::from(ARMOR)], Some(empty), ARMOR);
    }
    for row in 0..3u16 {
        for col in 0..u16::from(columns) {
            let num = 2 + col + row * u16::from(columns);
            ctx.slot(
                80.0 + f32::from(col) * 18.0,
                18.0 + f32::from(row) * 18.0,
                &slots[usize::from(num)],
                None,
                num,
            );
        }
    }
    let (hovered, shown_cursor) = ctx.finish(cursor_item);
    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);
    let [x0, y0, x1, y1] = PORTRAIT_BOX;
    let portrait = panel.rect([x0, y0, x1 - x0, y1 - y0]);
    let container = gesture_result(
        input,
        hovered,
        &panel,
        cursor,
        kind,
        slots,
        cursor_item,
        drag,
        last_click,
    );
    MountFrame {
        container,
        portrait,
        scale: panel.scale,
    }
}

/// The portrait: the mount as the world draws it, in the box as
/// `EntityPortraitWidget.extractEntityInInventoryFollowsMouse` poses it.
/// `at` is where the mount stands, which picks its render among
/// `renders`' same-kind entities.
pub fn portrait_preview(
    renders: &[eternal_render::renderer::pipelines::entity_renderer::EntityRenderInfo],
    entity: EntityKind,
    at: glam::DVec3,
    portrait: [f32; 4],
    scale: f32,
) -> Option<eternal_render::renderer::EntityPreview> {
    use glam::{Mat4, Vec3};

    let nearest = renders
        .iter()
        .filter(|info| info.entity_kind == entity)
        .min_by(|a, b| {
            let dist =
                |info: &eternal_render::renderer::pipelines::entity_renderer::EntityRenderInfo| {
                    (*info.position - at).length_squared()
                };
            dist(a).total_cmp(&dist(b))
        })?;
    let mut info = nearest.clone();
    let [x, y, w, h] = portrait;
    let centre = Vec3::new(x + w / 2.0, y + h / 2.0, 0.0);
    // A mount about as tall as the box is wide at 17 GUI units a block.
    let height = bounding_height(entity);
    let units = scale * 52.0 / (height * 1.35).max(1.6);
    let gui_pose = Mat4::from_translation(centre)
        * Mat4::from_scale(Vec3::new(units, units, -units))
        * Mat4::from_translation(Vec3::new(0.0, height / 2.0 + 0.25, 0.0))
        * Mat4::from_rotation_x(0.1)
        * Mat4::from_rotation_z(std::f32::consts::PI);
    info.position = eternal_core::components::Position::new(0.0, 0.0, 0.0);
    info.body_y_rot_deg = 195.0;
    info.head_y_rot_deg = 195.0;
    info.head_x_rot_deg = 0.0;
    info.walk_anim_pos = 0.0;
    info.walk_anim_speed = 0.0;
    info.light = eternal_terrain::chunk::block_lighter::LightLevels::FULL_BRIGHT;
    info.skip_cull = true;
    info.gui_pose = Some(Box::new(gui_pose));
    Some(eternal_render::renderer::EntityPreview {
        rect: portrait,
        info,
    })
}

/// A mount's hit box height, which sizes its portrait.
fn bounding_height(entity: EntityKind) -> f32 {
    match entity {
        EntityKind::Llama | EntityKind::TraderLlama => 1.87,
        EntityKind::Camel | EntityKind::CamelHusk => 2.375,
        EntityKind::Donkey => 1.5,
        EntityKind::Nautilus | EntityKind::ZombieNautilus => 0.95,
        _ => 1.6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn donkeys_take_a_saddle_but_no_armor() {
        assert!(saddle_slot_active(EntityKind::Donkey));
        assert!(!armor_slot_active(EntityKind::Donkey));
        assert!(armor_slot_active(EntityKind::Llama));
        assert!(!saddle_slot_active(EntityKind::Llama));
    }

    #[test]
    fn mount_menus_lay_out_two_slots_the_chest_then_the_inventory() {
        let kind = ContainerKind::Mount {
            columns: 5,
            entity: EntityKind::Donkey,
        };
        assert_eq!(kind.slot_count(), 2 + 15 + 36);
        assert_eq!(kind.inv_start(), 17);
        let none = ContainerKind::Mount {
            columns: 0,
            entity: EntityKind::Horse,
        };
        assert_eq!(none.slot_count(), 38);
    }
}
