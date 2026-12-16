//! How an item presents itself: its hover name, in its rarity colour, and
//! its durability or bundle bar (Eternal: from the UI's common helpers,
//! 2026-12-15 crate split).

use eternal_text::text::{WHITE, rgb};
use pomme_item::ItemStackData;
use pomme_item::components::{CustomName, ItemName};
use pomme_registry::tags::items::BUNDLES;
use pomme_text::Component;

use crate::player::bundle::Frac;

/// The hover-name component: custom name, else item-name component.
pub fn item_hover_component(data: &ItemStackData) -> Option<Component> {
    match data.component::<CustomName>() {
        Some(custom) => custom.name.component(),
        None => data.component::<ItemName>()?.name.component(),
    }
}

/// Vanilla `ItemStack.getStyledHoverName`: the hover name in its rarity color,
/// italic when custom. The name's own styling wins where it sets one.
pub fn styled_hover_name(data: &ItemStackData) -> Vec<eternal_text::text_span::TextSpan> {
    use pomme_item::components::Rarity;
    // Default-component rarities aren't synced; absent means common.
    let color = match data.component::<Rarity>() {
        Some(Rarity::Uncommon) => rgb(0xffff55),
        Some(Rarity::Rare) => rgb(0x55ffff),
        Some(Rarity::Epic) => rgb(0xff55ff),
        _ => WHITE,
    };
    // Eternal: italic as the parent style (vanilla `Style.withItalic(true)`
    // under the name), so a name saying `italic: false`, as Hypixel's all
    // do, stays upright. Pomme forced every span italic.
    let parent = pomme_text::ResolvedStyle {
        italic: data.component::<CustomName>().is_some(),
        ..Default::default()
    };
    item_hover_component(data)
        .map(|name| eternal_text::text::format_component_spans_with_parent(&name, &parent, color))
        .unwrap_or_else(|| item_display_spans(data, color))
}

/// The hover name as styled spans; `base_color` fills wherever the name
/// component carries no explicit color (vanilla's parent style).
pub fn item_display_spans(
    data: &ItemStackData,
    base_color: [f32; 4],
) -> Vec<eternal_text::text_span::TextSpan> {
    item_hover_component(data)
        .map(|name| eternal_text::text::format_component_spans(&name, base_color))
        .unwrap_or_else(|| {
            vec![eternal_text::text_span::TextSpan::new(
                eternal_text::lang::item_display_name(data.kind),
                base_color,
            )]
        })
}

/// Vanilla `Item.MAX_BAR_WIDTH`.
pub const MAX_BAR_WIDTH: i32 = 13;

/// Bar width and colour, following `BundleItem`'s override of `Item`'s bar.
pub fn item_bar(data: &ItemStackData) -> Option<(i32, [f32; 4])> {
    if BUNDLES.contains(&data.kind) {
        bundle_bar(data)
    } else {
        durability_bar(data)
    }
}

// BundleItem FULL_BAR_COLOR / BAR_COLOR: colorFromFloat(1, 1, .33, .33) and
// colorFromFloat(1, .44, .53, 1), channels floored.
pub const BUNDLE_FULL_BAR_COLOR: [f32; 4] = rgb(0xFF5454);

pub const BUNDLE_BAR_COLOR: [f32; 4] = rgb(0x7087FF);

pub fn bundle_bar(data: &ItemStackData) -> Option<(i32, [f32; 4])> {
    // getWeightSafe: an overflowing weight counts as full.
    let weight = crate::player::bundle::contents(data)
        .map_or(Some(Frac::ZERO), |c| {
            crate::player::bundle::weight(&c.items)
        })
        .unwrap_or(Frac::ONE);
    if weight.0 <= 0 {
        return None;
    }
    let width = (1 + weight.mul_and_truncate(12)).min(MAX_BAR_WIDTH as i64) as i32;
    let color = if weight.is_full() {
        BUNDLE_FULL_BAR_COLOR
    } else {
        BUNDLE_BAR_COLOR
    };
    Some((width, color))
}

/// Vanilla `Item` durability bar metrics for a damageable stack.
pub fn durability_bar(data: &ItemStackData) -> Option<(i32, [f32; 4])> {
    let (damage, max_damage) = data.durability()?;
    if max_damage <= 0 || damage == 0 {
        return None;
    }

    let max_width = MAX_BAR_WIDTH as f32;
    let width = (max_width - damage as f32 * max_width / max_damage as f32)
        .round()
        .clamp(0.0, max_width) as i32;
    let health = ((max_damage as f32 - damage as f32) / max_damage as f32).max(0.0);
    Some((width, durability_color(health)))
}

fn durability_color(health: f32) -> [f32; 4] {
    // Mth.hsvToRgb(health / 3, 1, 1) with vanilla's float order and truncation.
    let hue = health / 3.0;
    let scaled_hue = hue * 6.0;
    let sector = scaled_hue as i32 % 6;
    let fraction = scaled_hue - sector as f32;
    let p = 0.0;
    let q = 1.0 - fraction;
    let t = fraction;
    let (red, green, blue) = match sector {
        0 => (1.0, t, p),
        1 => (q, 1.0, p),
        2 => (p, 1.0, t),
        3 => (p, q, 1.0),
        4 => (t, p, 1.0),
        5 => (1.0, p, q),
        _ => unreachable!("durability hue must remain in the vanilla HSV range"),
    };
    let channel = |value: f32| ((value * 255.0) as i32).clamp(0, 255) as u32;
    rgb((channel(red) << 16) | (channel(green) << 8) | channel(blue))
}
