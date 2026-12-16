//! The selected bundle item and its tooltip; the bundle rules are in
//! `eternal_game::player::bundle` (Eternal, 2026-12-15 crate split).

pub use eternal_game::player::bundle::*;
use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, SpriteId, TooltipLine};
use pomme_item::ItemStackData;
use pomme_item::components::TooltipDisplay;

/// Vanilla's selected-bundle GUI model in place of the hovered slot's closed
/// icon: the definition's back layers, the selected stack, its front layers.
/// `push_slot` draws the hovered slot's back highlight right before its icon,
/// and the icon's decorations and front highlight stay drawn after it. Only
/// a definition whose `bundle/has_selected_item` holds a
/// `bundle/selected_item` composes the selected stack; any other draws
/// itself.
pub fn push_selected_icon(
    elements: &mut Vec<MenuElement>,
    data: &ItemStackData,
    selected: i32,
    render_assets: &eternal_bake::render_assets::BlockRenderAssets,
) {
    use eternal_bake::model::selected_bundle_layer_key;
    use eternal_game::player::inventory::item_resource_name;
    let Some(bundle) = eternal_bake::render_assets::item_definition(data)
        .filter(|def| render_assets.composes_bundle_selection(def))
    else {
        return;
    };
    let Some(selected) = usize::try_from(selected)
        .ok()
        .and_then(|i| contents(data)?.items.get(i)?.as_present().cloned())
    else {
        return;
    };
    let Some(index) = elements
        .iter()
        .position(|e| {
            matches!(
                e,
                MenuElement::Image {
                    sprite: SpriteId::SlotHighlightBack,
                    ..
                }
            )
        })
        .map(|i| i + 1)
    else {
        return;
    };
    let Some(&MenuElement::ItemIcon {
        x, y, w, h, owner, ..
    }) = elements.get(index)
    else {
        return;
    };
    let icon = |item_name, item_stack, owner| MenuElement::ItemIcon {
        x,
        y,
        w,
        h,
        item_name,
        item_stack,
        owner,
        item_tints: Vec::new(),
        tint: [1.0; 4],
    };
    let layer = |front| {
        let key = selected_bundle_layer_key(&bundle, front);
        render_assets
            .has_item_mesh(&key)
            .then(|| icon(key, None, owner))
    };
    // `BundleSelectedItemSpecialRenderer` draws a stack of its own, which
    // its holder neither uses nor selects.
    let inner = owner.map(|holder| eternal_bake::item_model::ItemHolder {
        using: None,
        selected: false,
        ..holder
    });
    let selected = icon(item_resource_name(selected.kind), Some(selected), inner);
    elements.splice(
        index..=index,
        layer(false)
            .into_iter()
            .chain([selected])
            .chain(layer(true)),
    );
}

/// Vanilla `BundleItem.getTooltipImage`: the bundle tooltip under its name,
/// or just the name when `TooltipDisplay` hides the contents. `footer` is the
/// tooltip's lines after the name, which the image goes ahead of; the last
/// argument is the cursor, the screen size and the GUI scale.
// TODO: the name's lore and advanced lines, once containers show item
// tooltips; and `TOOLTIP_STYLE`'s custom sprites.
pub fn push_tooltip(
    elements: &mut Vec<MenuElement>,
    data: &ItemStackData,
    selected: i32,
    footer: Vec<TooltipLine>,
    (cursor, screen_w, screen_h, gui_scale): ((f32, f32), f32, f32, f32),
) {
    let display = data.component::<TooltipDisplay>();
    if display.as_ref().is_some_and(|d| d.hide_tooltip) {
        return;
    }
    let title = eternal_game::item_display::styled_hover_name(data);
    let (x, y) = cursor;
    let scale = eternal_text::text::FONT_SIZE * gui_scale;
    let contents_shown = display.is_none_or(|d| {
        !d.hidden_components
            .contains(&pomme_registry::builtin::DataComponentKind::BundleContents)
    });
    let image = contents(data)
        .filter(|_| contents_shown)
        .and_then(|contents| Some((weight(&contents.items)?, contents.items)));
    elements.push(match image {
        Some((weight, items)) => MenuElement::BundleTooltip {
            x,
            y,
            title,
            items,
            item_icons: Vec::new(),
            selected,
            weight,
            footer,
            scale,
            screen_w,
            screen_h,
        },
        None => MenuElement::TooltipLines {
            x,
            y,
            lines: std::iter::once(TooltipLine::from_spans(title))
                .chain(footer)
                .collect(),
            scale,
            screen_w,
            screen_h,
        },
    });
}
