//! Eternal: a shulker box's contents as a 9x3 grid in its tooltip, modelled
//! on the bundle's. Purely client-side: it shows the `container` component
//! the server sent.

// Eternal: in `eternal_render::renderer::gui` (2026-12-15 crate split).
pub use eternal_render::renderer::gui::{SHULKER_COLUMNS as COLUMNS, SHULKER_ROWS as ROWS};
use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, TooltipLine};
use pomme_item::components::{ContainerContents, TooltipDisplay};
use pomme_item::{ItemStack, ItemStackData};
use pomme_registry::builtin::{DataComponentKind, ItemKind};
pub const SLOTS: usize = COLUMNS * ROWS;

/// The shulker box item's colour, which tints the grid; `None` for any other
/// item. The undyed box has its entity's purple.
pub fn tint(kind: ItemKind) -> Option<[f32; 3]> {
    let hex: u32 = match kind {
        ItemKind::ShulkerBox => 0x976997,
        ItemKind::WhiteShulkerBox => 0xF9FFFE,
        ItemKind::OrangeShulkerBox => 0xF9801D,
        ItemKind::MagentaShulkerBox => 0xC74EBD,
        ItemKind::LightBlueShulkerBox => 0x3AB3DA,
        ItemKind::YellowShulkerBox => 0xFED83D,
        ItemKind::LimeShulkerBox => 0x80C71F,
        ItemKind::PinkShulkerBox => 0xF38BAA,
        ItemKind::GrayShulkerBox => 0x474F52,
        ItemKind::LightGrayShulkerBox => 0x9D9D97,
        ItemKind::CyanShulkerBox => 0x169C9C,
        ItemKind::PurpleShulkerBox => 0x8932B8,
        ItemKind::BlueShulkerBox => 0x3C44AA,
        ItemKind::BrownShulkerBox => 0x835432,
        ItemKind::GreenShulkerBox => 0x5E7C16,
        ItemKind::RedShulkerBox => 0xB02E26,
        ItemKind::BlackShulkerBox => 0x1D1D21,
        _ => return None,
    };
    Some([16, 8, 0].map(|shift| ((hex >> shift) & 0xff) as f32 / 255.0))
}

/// The 27 slots of a shulker box with something in it, in place; `None` for
/// another item, an empty box, or one whose tooltip hides its contents.
pub fn slots(data: &ItemStackData) -> Option<Vec<ItemStack>> {
    tint(data.kind)?;
    if let Some(display) = data.component::<TooltipDisplay>()
        && (display.hide_tooltip
            || display
                .hidden_components
                .contains(&DataComponentKind::Container))
    {
        return None;
    }
    let contents = data.component::<ContainerContents>()?;
    if contents.is_empty() {
        return None;
    }
    let mut slots = contents.slots;
    slots.resize(SLOTS, ItemStack::Empty);
    Some(slots)
}

/// Pushes the shulker box's tooltip in place of its plain `lines` (the name
/// and then the rest) when it has contents to show, and says whether it did.
/// Vanilla's own list of the first few item names is not drawn: the grid
/// shows them all.
pub fn push_tooltip(
    elements: &mut Vec<MenuElement>,
    data: &ItemStackData,
    lines: &[TooltipLine],
    (cursor, screen_w, screen_h, gui_scale): ((f32, f32), f32, f32, f32),
) -> bool {
    let (Some(tint), Some(items), Some((name, footer))) =
        (tint(data.kind), slots(data), lines.split_first())
    else {
        return false;
    };
    elements.push(MenuElement::ShulkerTooltip {
        x: cursor.0,
        y: cursor.1,
        title: name.spans.clone(),
        items,
        item_icons: Vec::new(),
        tint,
        footer: footer
            .iter()
            .map(|line| TooltipLine {
                spans: line.spans.clone(),
                right_align: line.right_align,
            })
            .collect(),
        scale: eternal_text::text::FONT_SIZE * gui_scale,
        screen_w,
        screen_h,
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_contents(kind: ItemKind, slots: Vec<ItemStack>) -> ItemStackData {
        ItemStackData::new(kind, 1).with(&ContainerContents { slots })
    }

    #[test]
    fn only_shulker_boxes_are_tinted() {
        assert!(tint(ItemKind::RedShulkerBox).is_some());
        assert!(tint(ItemKind::ShulkerBox).is_some());
        assert!(tint(ItemKind::Chest).is_none());
        assert_eq!(
            tint(ItemKind::RedShulkerBox),
            Some([176.0 / 255.0, 46.0 / 255.0, 38.0 / 255.0])
        );
    }

    #[test]
    fn slots_pad_to_the_whole_grid() {
        let data = with_contents(
            ItemKind::BlueShulkerBox,
            vec![ItemStack::Empty, ItemStack::new(ItemKind::Diamond, 5)],
        );
        let slots = slots(&data).unwrap();
        assert_eq!(slots.len(), SLOTS);
        assert!(slots[0].as_present().is_none());
        assert_eq!(slots[1].count(), 5);
    }

    #[test]
    fn an_empty_or_plain_or_other_box_shows_no_grid() {
        assert!(slots(&ItemStackData::new(ItemKind::RedShulkerBox, 1)).is_none());
        assert!(
            slots(&with_contents(
                ItemKind::RedShulkerBox,
                vec![ItemStack::Empty; 4]
            ))
            .is_none()
        );
        let chest = with_contents(ItemKind::Chest, vec![ItemStack::new(ItemKind::Stone, 1)]);
        assert!(slots(&chest).is_none());
    }

    #[test]
    fn a_hidden_container_shows_no_grid() {
        let data = with_contents(
            ItemKind::RedShulkerBox,
            vec![ItemStack::new(ItemKind::Stone, 1)],
        );
        assert!(slots(&data).is_some());
        let hidden = data.with(&TooltipDisplay {
            hidden_components: vec![DataComponentKind::Container],
            ..Default::default()
        });
        assert!(slots(&hidden).is_none());
    }

    #[test]
    fn the_grid_replaces_the_name_lines_only_with_contents() {
        let lines = vec![TooltipLine::new("Red Shulker Box".into(), [1.0; 4])];
        let mut elements = Vec::new();
        let plain = ItemStackData::new(ItemKind::RedShulkerBox, 1);
        assert!(!push_tooltip(
            &mut elements,
            &plain,
            &lines,
            ((0.0, 0.0), 800.0, 600.0, 2.0)
        ));
        let full = with_contents(
            ItemKind::RedShulkerBox,
            vec![ItemStack::new(ItemKind::Stone, 2)],
        );
        assert!(push_tooltip(
            &mut elements,
            &full,
            &lines,
            ((0.0, 0.0), 800.0, 600.0, 2.0)
        ));
        assert_eq!(elements.len(), 1);
    }
}
