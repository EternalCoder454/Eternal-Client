//! Eternal: the grindstone, loom, cartography table and beacon screens
//! (vanilla `GrindstoneScreen`, `LoomScreen`, `CartographyTableScreen` and
//! `BeaconScreen` with their menus). Layouts come from 26.4's classes.
//!
//! The banner preview is flat: each layer's `entity/banner` texture region
//! tinted by its dye, not the `BannerFlagModel`. The cartography table draws
//! its frame sprites but not the map's pixels, which the client doesn't keep.

use std::time::Instant;

use pomme_item::{ItemStack, ItemStackData};
use pomme_registry::builtin::{DataComponentKind, ItemKind};

use super::common::{push_item_glyph, push_tooltip_lines};
use super::container::{
    ContainerInput, ContainerResult, DragState, Panel, SlotCtx, gesture_result, panel_at,
    push_cursor_stack, push_panel, push_transparent_background,
};
use crate::mob_effect::MOB_EFFECTS;
use crate::player::inventory::item_resource_name;
use crate::player::menu_click::ContainerKind;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId, TooltipLine};
use crate::ui::text::TextSpan;

/// The banner pattern textures `SpriteId::BannerPattern` indexes, `base`
/// first (the banner's own layer).
pub const BANNER_PATTERN_ASSETS: [&str; 43] = [
    "base",
    "border",
    "bricks",
    "circle",
    "creeper",
    "cross",
    "curly_border",
    "diagonal_left",
    "diagonal_right",
    "diagonal_up_left",
    "diagonal_up_right",
    "flow",
    "flower",
    "globe",
    "gradient",
    "gradient_up",
    "guster",
    "half_horizontal",
    "half_horizontal_bottom",
    "half_vertical",
    "half_vertical_right",
    "mojang",
    "piglin",
    "rhombus",
    "skull",
    "small_stripes",
    "square_bottom_left",
    "square_bottom_right",
    "square_top_left",
    "square_top_right",
    "straight_cross",
    "stripe_bottom",
    "stripe_center",
    "stripe_downleft",
    "stripe_downright",
    "stripe_left",
    "stripe_middle",
    "stripe_right",
    "stripe_top",
    "triangle_bottom",
    "triangle_top",
    "triangles_bottom",
    "triangles_top",
];

/// `tags/banner_pattern/no_item_required`, in the tag's order, which is the
/// loom's.
const NO_ITEM_REQUIRED: [&str; 32] = [
    "square_bottom_left",
    "square_bottom_right",
    "square_top_left",
    "square_top_right",
    "stripe_bottom",
    "stripe_top",
    "stripe_left",
    "stripe_right",
    "stripe_center",
    "stripe_middle",
    "stripe_downright",
    "stripe_downleft",
    "small_stripes",
    "cross",
    "straight_cross",
    "triangle_bottom",
    "triangle_top",
    "triangles_bottom",
    "triangles_top",
    "diagonal_left",
    "diagonal_up_right",
    "diagonal_up_left",
    "diagonal_right",
    "circle",
    "rhombus",
    "half_vertical",
    "half_horizontal",
    "half_vertical_right",
    "half_horizontal_bottom",
    "border",
    "gradient",
    "gradient_up",
];

/// `ItemTags.BEACON_PAYMENT_ITEMS`.
pub fn is_beacon_payment(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::NetheriteIngot
            | ItemKind::Emerald
            | ItemKind::Diamond
            | ItemKind::GoldIngot
            | ItemKind::IronIngot
    )
}

/// `GrindstoneMenu`'s input slots take damageable or enchanted items;
/// durability and enchantments aren't checked here, so the server settles
/// the rest.
pub fn grindstone_accepts(_item: &ItemStackData) -> bool {
    true
}

/// A `*_banner` item (`BannerItem`).
pub fn is_banner(kind: ItemKind) -> bool {
    item_resource_name(kind).ends_with("_banner")
}

/// A `*_banner_pattern` item (`ItemTags.LOOM_PATTERNS`).
pub fn is_banner_pattern(kind: ItemKind) -> bool {
    item_resource_name(kind).ends_with("_banner_pattern")
}

/// The dye colour a banner item is, as a `DyeColor` ordinal.
fn banner_color(kind: ItemKind) -> u8 {
    let name = item_resource_name(kind);
    let color = name.trim_end_matches("_banner");
    crate::world::block_entity::DYE_COLOR_NAMES
        .iter()
        .position(|&n| n == color)
        .unwrap_or(0) as u8
}

/// The patterns a loom lists for the pattern item `stack`
/// (`LoomMenu.getSelectablePatterns`): indices into
/// [`BANNER_PATTERN_ASSETS`].
pub fn selectable_patterns(stack: Option<&ItemStackData>) -> Vec<usize> {
    let index_of = |name: &str| BANNER_PATTERN_ASSETS.iter().position(|&n| n == name);
    let Some(stack) = stack else {
        return NO_ITEM_REQUIRED
            .iter()
            .filter_map(|n| index_of(n))
            .collect();
    };
    let Some(bytes) = stack
        .component_patch
        .get(DataComponentKind::ProvidesBannerPatterns)
    else {
        return Vec::new();
    };
    // A `TagKey`: its identifier as a string.
    let Some(text) = read_string(&mut &bytes[..]) else {
        return Vec::new();
    };
    let path = text.rsplit(':').next().unwrap_or(&text);
    let name = path.strip_prefix("pattern_item/").unwrap_or(path);
    let name = match name {
        "field_masoned" => "bricks",
        "bordure_indented" => "curly_border",
        other => other,
    };
    index_of(name).into_iter().collect()
}

fn read_varint(bytes: &mut &[u8]) -> Option<u32> {
    let mut value = 0u32;
    for shift in (0..35).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u32::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn read_string(bytes: &mut &[u8]) -> Option<String> {
    let len = read_varint(bytes)? as usize;
    if bytes.len() < len {
        return None;
    }
    let (text, rest) = bytes.split_at(len);
    *bytes = rest;
    String::from_utf8(text.to_vec()).ok()
}

/// A banner stack's `banner_patterns` layers: the pattern texture
/// ([`BANNER_PATTERN_ASSETS`] index) and the dye ordinal of each.
pub fn banner_layers(
    stack: &ItemStackData,
    registries: &crate::net::registry_holder::RegistryHolder,
) -> Vec<(usize, u8)> {
    let Some(bytes) = stack.component_patch.get(DataComponentKind::BannerPatterns) else {
        return Vec::new();
    };
    let mut bytes = bytes;
    let Some(count) = read_varint(&mut bytes) else {
        return Vec::new();
    };
    let registry = pomme_registry::Identifier::new("minecraft:banner_pattern");
    let mut layers = Vec::new();
    for _ in 0..count {
        let Some(holder) = read_varint(&mut bytes) else {
            break;
        };
        let asset = if holder == 0 {
            let asset = read_string(&mut bytes);
            let _translation = read_string(&mut bytes);
            asset
        } else {
            registries.entry(&registry, holder - 1).map(|(name, data)| {
                data.string("asset_id")
                    .map_or_else(|| name.to_string(), |s| s.to_str().to_string())
            })
        };
        let Some(color) = read_varint(&mut bytes) else {
            break;
        };
        let Some(asset) = asset else {
            continue;
        };
        let asset = asset.strip_prefix("minecraft:").unwrap_or(&asset);
        if let Some(index) = BANNER_PATTERN_ASSETS.iter().position(|&n| n == asset) {
            layers.push((index, color as u8));
        }
    }
    layers
}

/// A flat banner: the base in `base_color`, then each layer, in the GUI-unit
/// `rect` of the panel. The flag's front face is the texture's
/// `(1, 1)` to `(21, 41)` region of 64.
fn push_flat_banner(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    rect: [f32; 4],
    base_color: [f32; 4],
    layers: &[(usize, [f32; 4])],
) {
    let [x, y, w, h] = panel.rect(rect);
    let src_rect = [1.0 / 64.0, 1.0 / 64.0, 21.0 / 64.0, 41.0 / 64.0];
    for (index, tint) in std::iter::once(&(0, base_color)).chain(layers) {
        elements.push(MenuElement::SubImage {
            x,
            y,
            w,
            h,
            sprite: SpriteId::BannerPattern(*index as u8),
            src_rect,
            tint: *tint,
        });
    }
}

fn plain_lines(text: &str) -> Vec<TooltipLine> {
    vec![TooltipLine::from_spans(vec![TextSpan::new(
        text.to_string(),
        [1.0; 4],
    )])]
}

/// The grindstone: two inputs, the result and an error mark.
#[allow(clippy::too_many_arguments)]
pub fn build_grindstone(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    kind: ContainerKind,
    slots: &[ItemStack],
    title: &str,
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
    gs: f32,
) -> ContainerResult {
    let panel = push_panel(
        elements,
        screen_w,
        screen_h,
        gs,
        166.0,
        SpriteId::GrindstoneBackground,
    );
    panel.label(elements, 8.0, 6.0, title);
    panel.inventory_label(elements, 72.0);
    let empty = |n: usize| slots.get(n).is_none_or(ItemStack::is_empty);
    if (!empty(0) || !empty(1)) && empty(2) {
        panel.image(elements, SpriteId::GrindstoneError, 92.0, 31.0, 28.0, 21.0);
    }
    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    ctx.player_rows(slots, 3, 30, 84.0);
    ctx.slot(49.0, 19.0, &slots[0], None, 0);
    ctx.slot(49.0, 40.0, &slots[1], None, 1);
    ctx.slot(129.0, 34.0, &slots[2], None, 2);
    let (hovered, shown_cursor) = ctx.finish(cursor_item);
    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);
    gesture_result(
        input,
        hovered,
        &panel,
        cursor,
        kind,
        slots,
        cursor_item,
        drag,
        last_click,
    )
}

/// The cartography table: a map, paper, a map or glass, and the result.
#[allow(clippy::too_many_arguments)]
pub fn build_cartography(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    kind: ContainerKind,
    slots: &[ItemStack],
    title: &str,
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
    gs: f32,
) -> ContainerResult {
    let panel = push_panel(
        elements,
        screen_w,
        screen_h,
        gs,
        166.0,
        SpriteId::CartographyBackground,
    );
    panel.label(elements, 8.0, 4.0, title);
    panel.inventory_label(elements, 72.0);
    // `extractResultingMap` draws the frame for what the second slot does to
    // the map; the map's own pixels aren't kept client-side.
    if slots.first().is_some_and(ItemStack::is_present) {
        match slots.get(1).and_then(ItemStack::as_present).map(|s| s.kind) {
            Some(ItemKind::Paper) => {
                panel.image(
                    elements,
                    SpriteId::CartographyScaledMap,
                    67.0,
                    13.0,
                    66.0,
                    66.0,
                );
            }
            Some(ItemKind::Map) => {
                panel.image(
                    elements,
                    SpriteId::CartographyDuplicatedMap,
                    83.0,
                    13.0,
                    50.0,
                    66.0,
                );
                panel.image(
                    elements,
                    SpriteId::CartographyDuplicatedMap,
                    67.0,
                    29.0,
                    50.0,
                    66.0,
                );
            }
            Some(ItemKind::GlassPane) => {
                panel.image(elements, SpriteId::CartographyMap, 67.0, 13.0, 66.0, 66.0);
                panel.image(
                    elements,
                    SpriteId::CartographyLocked,
                    118.0,
                    60.0,
                    10.0,
                    14.0,
                );
            }
            _ => {}
        }
    }
    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    ctx.player_rows(slots, 3, 30, 84.0);
    ctx.slot(15.0, 15.0, &slots[0], None, 0);
    ctx.slot(15.0, 52.0, &slots[1], None, 1);
    ctx.slot(145.0, 39.0, &slots[2], None, 2);
    let (hovered, shown_cursor) = ctx.finish(cursor_item);
    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);
    gesture_result(
        input,
        hovered,
        &panel,
        cursor,
        kind,
        slots,
        cursor_item,
        drag,
        last_click,
    )
}

/// What the loom screen keeps between frames.
#[derive(Default)]
pub struct LoomState {
    /// The first row of patterns shown.
    scroll_row: usize,
    scrolling: bool,
}

const LOOM_COLUMNS: usize = 4;
const LOOM_ROWS: usize = 4;

/// What a loom frame asks for.
pub struct LoomFrame {
    pub container: ContainerResult,
    /// The pattern button picked, for `container_button_click`.
    pub pattern: Option<u32>,
}

#[allow(clippy::too_many_arguments)]
pub fn build_loom(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    scroll: f32,
    kind: ContainerKind,
    slots: &[ItemStack],
    data: &mut [i16],
    title: &str,
    state: &mut LoomState,
    registries: &crate::net::registry_holder::RegistryHolder,
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
    gs: f32,
) -> LoomFrame {
    use crate::renderer::pipelines::entity_renderer::dye_color_tint;

    let panel = push_panel(
        elements,
        screen_w,
        screen_h,
        gs,
        166.0,
        SpriteId::LoomBackground,
    );
    panel.label(elements, 8.0, 4.0, title);
    panel.inventory_label(elements, 72.0);

    let banner = slots.first().and_then(ItemStack::as_present);
    let dye = slots.get(1).and_then(ItemStack::as_present);
    let pattern_item = slots.get(2).and_then(ItemStack::as_present);
    let result = slots.get(3).and_then(ItemStack::as_present);
    let max_patterns = banner.is_some_and(|b| banner_layers(b, registries).len() >= 6);
    let selectable = match (banner, dye) {
        (Some(_), Some(_)) if !max_patterns => selectable_patterns(pattern_item),
        _ => Vec::new(),
    };
    // Nothing to select: an unrecognised pattern item lists nothing.
    let selectable = if pattern_item.is_some() && !is_banner_pattern_stack(pattern_item) {
        Vec::new()
    } else {
        selectable
    };
    let show = !selectable.is_empty();
    let rows = selectable.len().div_ceil(LOOM_COLUMNS);
    let max_scroll = rows.saturating_sub(LOOM_ROWS);
    state.scroll_row = state.scroll_row.min(max_scroll);
    let scrollable = max_scroll > 0;

    // Scrolling: the wheel a row a tick, the grip dragged.
    if show && scrollable {
        if scroll != 0.0 {
            let rows = state.scroll_row as f32 - scroll;
            state.scroll_row = (rows.round().max(0.0) as usize).min(max_scroll);
        }
        if state.scrolling && input.cursor_moved {
            let top = panel.oy + 13.0 * panel.scale;
            let height = 56.0 * panel.scale;
            let grip = 7.5 * panel.scale;
            let t = ((cursor.1 - top - grip) / (height - 2.0 * grip)).clamp(0.0, 1.0);
            state.scroll_row = (t * max_scroll as f32 + 0.5) as usize;
        }
    } else {
        state.scrolling = false;
    }
    if input.mouse_released {
        state.scrolling = false;
    }

    let dye_color = dye
        .and_then(|d| d.component::<pomme_item::components::Dye>())
        .map_or(0, |d| d.color.id() as u8);
    let selected = usize::try_from(data[0]).ok();

    // Slot icons and the result preview, over the background.
    let empty = |n: usize| slots.get(n).is_none_or(ItemStack::is_empty);
    let _ = empty;
    if let Some(result) = result
        && !max_patterns
    {
        let layers = banner_layers(result, registries)
            .into_iter()
            .map(|(index, color)| (index, dye_color_tint(color)))
            .collect::<Vec<_>>();
        push_flat_banner(
            elements,
            &panel,
            [141.0, 8.0, 20.0, 40.0],
            dye_color_tint(banner_color(result.kind)),
            &layers,
        );
    } else if max_patterns {
        panel.image(elements, SpriteId::LoomError, 138.0, 52.0, 26.0, 26.0);
    }

    let mut picked = None;
    let mut tooltip = None;
    if show {
        let clicked = input.left_pressed;
        for (pos, &pattern) in selectable
            .iter()
            .enumerate()
            .skip(state.scroll_row * LOOM_COLUMNS)
            .take(LOOM_COLUMNS * LOOM_ROWS)
        {
            let at = pos - state.scroll_row * LOOM_COLUMNS;
            let rect = [
                60.0 + (at % LOOM_COLUMNS) as f32 * 14.0,
                13.0 + (at / LOOM_COLUMNS) as f32 * 14.0,
                14.0,
                14.0,
            ];
            let hovering = panel.holds(cursor, rect);
            let sprite = if selected == Some(pos) {
                SpriteId::LoomPatternSelected
            } else if hovering {
                SpriteId::LoomPatternHighlighted
            } else {
                SpriteId::LoomPattern
            };
            panel.image(elements, sprite, rect[0], rect[1], rect[2], rect[3]);
            // The pattern in the dye's colour over a gray base.
            push_flat_banner(
                elements,
                &panel,
                [rect[0] + 4.0, rect[1] + 1.0, 6.0, 12.0],
                dye_color_tint(7),
                &[(pattern, dye_color_tint(dye_color))],
            );
            if hovering {
                tooltip = Some(pattern);
                if clicked && selected != Some(pos) {
                    picked = Some(pos);
                }
            }
        }
        if clicked
            && picked.is_none()
            && scrollable
            && panel.holds(cursor, [119.0, 13.0, 12.0, 56.0])
        {
            state.scrolling = true;
        }
    }
    let travel = if max_scroll > 0 {
        41.0 * state.scroll_row as f32 / max_scroll as f32
    } else {
        0.0
    };
    panel.image(
        elements,
        if show && scrollable {
            SpriteId::LoomScroller
        } else {
            SpriteId::LoomScrollerDisabled
        },
        119.0,
        13.0 + travel.trunc(),
        12.0,
        15.0,
    );
    if let Some(pos) = picked {
        data[0] = pos as i16;
    }

    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    ctx.player_rows(slots, 4, 31, 84.0);
    ctx.slot(13.0, 26.0, &slots[0], Some(SpriteId::EmptyBanner), 0);
    ctx.slot(33.0, 26.0, &slots[1], Some(SpriteId::EmptyDye), 1);
    ctx.slot(23.0, 45.0, &slots[2], Some(SpriteId::EmptyBannerPattern), 2);
    ctx.slot(143.0, 57.0, &slots[3], None, 3);
    let (hovered, shown_cursor) = ctx.finish(cursor_item);
    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);
    if hovered.is_none()
        && let Some(pattern) = tooltip
    {
        let name = BANNER_PATTERN_ASSETS[pattern];
        let key = format!(
            "block.minecraft.banner.{name}.{}",
            crate::world::block_entity::DYE_COLOR_NAMES[usize::from(dye_color)]
        );
        let text = crate::lang::translate(&key).unwrap_or(name);
        push_tooltip_lines(elements, cursor, screen_w, screen_h, gs, plain_lines(text));
    }

    let container = if picked.is_some() {
        ContainerResult {
            clicked_outside: false,
            ops: Vec::new(),
            button: None,
            hovered,
            pointer: false,
        }
    } else {
        gesture_result(
            input,
            hovered,
            &panel,
            cursor,
            kind,
            slots,
            cursor_item,
            drag,
            last_click,
        )
    };
    LoomFrame {
        container,
        pattern: picked.map(|pos| pos as u32),
    }
}

fn is_banner_pattern_stack(stack: Option<&ItemStackData>) -> bool {
    stack.is_some_and(|s| is_banner_pattern(s.kind))
}

/// The effects `BeaconBlockEntity.BEACON_EFFECTS` offers per tier, as
/// `MOB_EFFECTS` indices: speed and haste, resistance and jump boost,
/// strength, then regeneration.
const BEACON_TIERS: [&[u8]; 4] = [&[0, 2], &[10, 7], &[4], &[9]];

/// What the beacon screen keeps between frames: the picked effects, as
/// `MOB_EFFECTS` indices, which a data change from the server overwrites.
#[derive(Default)]
pub struct BeaconState {
    primary: Option<u8>,
    secondary: Option<u8>,
    seen: Option<[i16; 2]>,
}

/// `BeaconMenu.decodeEffect`: 0 is none, else the registry id plus one.
fn decode_effect(value: i16) -> Option<u8> {
    let id = usize::try_from(value).ok()?.checked_sub(1)?;
    (id < MOB_EFFECTS.len()).then_some(id as u8)
}

/// What a beacon frame asks for.
pub struct BeaconFrame {
    pub container: ContainerResult,
    /// Confirm pressed: the effects to send with `set_beacon`, as registry
    /// ids; the screen closes.
    pub confirm: Option<(Option<u32>, Option<u32>)>,
    /// Cancel pressed: the screen closes.
    pub cancel: bool,
}

fn effect_name(effect: u8) -> String {
    let name = MOB_EFFECTS[usize::from(effect)].name;
    crate::lang::translate(&format!("effect.minecraft.{name}"))
        .unwrap_or(name)
        .to_string()
}

#[allow(clippy::too_many_arguments)]
pub fn build_beacon(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    kind: ContainerKind,
    slots: &[ItemStack],
    data: &[i16],
    state: &mut BeaconState,
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
    gs: f32,
) -> BeaconFrame {
    push_transparent_background(elements, screen_w, screen_h);
    let panel = panel_at(screen_w, screen_h, gs, 230.0, 219.0, 0.0);
    panel.image(elements, SpriteId::BeaconBackground, 0.0, 0.0, 230.0, 219.0);

    let levels = i32::from(data[0]);
    // `dataChanged`: the server's effects replace the picked ones.
    let seen = [data[1], data[2]];
    if state.seen != Some(seen) {
        state.seen = Some(seen);
        state.primary = decode_effect(seen[0]);
        state.secondary = decode_effect(seen[1]);
    }

    for (label, x, key, fallback) in [
        (
            62.0,
            62.0,
            "block.minecraft.beacon.primary",
            "Primary Power",
        ),
        (
            169.0,
            169.0,
            "block.minecraft.beacon.secondary",
            "Secondary Power",
        ),
    ] {
        let _ = label;
        let text = crate::lang::translate(key).unwrap_or(fallback);
        let [px, py, _, _] = panel.rect([x, 10.0, 0.0, 0.0]);
        elements.push(MenuElement::Text {
            x: px,
            y: py,
            text: text.to_string(),
            scale: super::common::FONT_SIZE * panel.scale,
            color: [0.878, 0.878, 0.878, 1.0],
            centered: true,
        });
    }
    // The payment items over the background.
    for (x, item) in [
        (20.0, "netherite_ingot"),
        (41.0, "emerald"),
        (63.0, "diamond"),
        (86.0, "gold_ingot"),
        (108.0, "iron_ingot"),
    ] {
        push_item_glyph(
            elements,
            panel.rect([x, 109.0, 16.0, 16.0]),
            item.to_string(),
            None,
            None,
        );
    }

    let has_payment = slots.first().is_some_and(ItemStack::is_present);
    let clicked = input.left_pressed;
    let mut tooltip: Option<String> = None;
    // (rect, effect, primary, tier, upgrade)
    let mut buttons: Vec<([f32; 4], u8, bool, i32, bool)> = Vec::new();
    for (tier, effects) in BEACON_TIERS.iter().enumerate().take(3) {
        let count = effects.len() as f32;
        let width = count * 22.0 + (count - 1.0) * 2.0;
        for (c, &effect) in effects.iter().enumerate() {
            let x = 76.0 + c as f32 * 24.0 - (width / 2.0).trunc();
            let y = 22.0 + tier as f32 * 25.0;
            buttons.push(([x, y, 22.0, 22.0], effect, true, tier as i32, false));
        }
    }
    {
        let effects = BEACON_TIERS[3];
        let count = effects.len() as f32 + 1.0;
        let width = count * 22.0 + (count - 1.0) * 2.0;
        for (c, &effect) in effects.iter().enumerate() {
            let x = 167.0 + c as f32 * 24.0 - (width / 2.0).trunc();
            buttons.push(([x, 47.0, 22.0, 22.0], effect, false, 3, false));
        }
        if let Some(primary) = state.primary {
            let x = 167.0 + (count - 1.0) * 24.0 - (width / 2.0).trunc();
            buttons.push(([x, 47.0, 22.0, 22.0], primary, false, 3, true));
        }
    }
    let mut pressed = None;
    for &(rect, effect, is_primary, tier, upgrade) in &buttons {
        let active = tier < levels;
        let selected = Some(effect)
            == if is_primary {
                state.primary
            } else {
                state.secondary
            };
        let hovering = panel.holds(cursor, rect);
        let sprite = if !active {
            SpriteId::BeaconButtonDisabled
        } else if selected {
            SpriteId::BeaconButtonSelected
        } else if hovering {
            SpriteId::BeaconButtonHighlighted
        } else {
            SpriteId::BeaconButton
        };
        panel.image(elements, sprite, rect[0], rect[1], rect[2], rect[3]);
        panel.image(
            elements,
            SpriteId::MobEffect(effect),
            rect[0] + 2.0,
            rect[1] + 2.0,
            18.0,
            18.0,
        );
        if hovering {
            let mut name = effect_name(effect);
            if upgrade {
                name.push_str(" II");
            }
            tooltip = Some(name);
            if clicked && active && !selected {
                pressed = Some((effect, is_primary));
            }
        }
    }
    let confirm_rect = [164.0, 107.0, 22.0, 22.0];
    let cancel_rect = [190.0, 107.0, 22.0, 22.0];
    let confirm_active = has_payment && state.primary.is_some();
    let mut confirm = None;
    let mut cancel = false;
    for (rect, icon, active, label) in [
        (
            confirm_rect,
            SpriteId::BeaconConfirm,
            confirm_active,
            ("gui.done", "Done"),
        ),
        (
            cancel_rect,
            SpriteId::BeaconCancel,
            true,
            ("gui.cancel", "Cancel"),
        ),
    ] {
        let hovering = panel.holds(cursor, rect);
        let sprite = if !active {
            SpriteId::BeaconButtonDisabled
        } else if hovering {
            SpriteId::BeaconButtonHighlighted
        } else {
            SpriteId::BeaconButton
        };
        panel.image(elements, sprite, rect[0], rect[1], rect[2], rect[3]);
        panel.image(elements, icon, rect[0] + 2.0, rect[1] + 2.0, 18.0, 18.0);
        if hovering {
            tooltip = Some(
                crate::lang::translate(label.0)
                    .unwrap_or(label.1)
                    .to_string(),
            );
            if clicked && active {
                if icon == SpriteId::BeaconConfirm {
                    confirm = Some((state.primary.map(u32::from), state.secondary.map(u32::from)));
                } else {
                    cancel = true;
                }
            }
        }
    }
    // `BeaconPowerButton.onPress`.
    if let Some((effect, is_primary)) = pressed {
        if is_primary {
            state.primary = Some(effect);
            if state.secondary != Some(effect) {
                state.secondary = None;
            }
        } else {
            state.secondary = Some(effect);
        }
    }

    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    ctx.player_rows_at(slots, 1, 28, 36.0, 137.0);
    ctx.slot(136.0, 110.0, &slots[0], None, 0);
    let (hovered, shown_cursor) = ctx.finish(cursor_item);
    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);
    if hovered.is_none()
        && let Some(text) = tooltip
    {
        push_tooltip_lines(elements, cursor, screen_w, screen_h, gs, plain_lines(&text));
    }

    let on_button = pressed.is_some() || confirm.is_some() || cancel;
    let container = if on_button {
        ContainerResult {
            clicked_outside: false,
            ops: Vec::new(),
            button: None,
            hovered,
            pointer: false,
        }
    } else {
        gesture_result(
            input,
            hovered,
            &panel,
            cursor,
            kind,
            slots,
            cursor_item,
            drag,
            last_click,
        )
    };
    BeaconFrame {
        container,
        confirm,
        cancel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loom_lists_the_no_item_patterns_without_a_pattern_item() {
        let patterns = selectable_patterns(None);
        assert_eq!(patterns.len(), 32);
        assert_eq!(BANNER_PATTERN_ASSETS[patterns[0]], "square_bottom_left");
        assert!(!patterns.contains(&0), "the base layer is never listed");
    }

    #[test]
    fn effects_decode_as_the_registry_id_plus_one() {
        assert_eq!(decode_effect(0), None);
        assert_eq!(decode_effect(1), Some(0));
        assert_eq!(decode_effect(3), Some(2));
        assert_eq!(decode_effect(-1), None);
        assert_eq!(decode_effect(500), None);
    }

    #[test]
    fn every_beacon_effect_has_an_icon_name() {
        for tier in BEACON_TIERS {
            for &effect in tier {
                assert!(!MOB_EFFECTS[usize::from(effect)].name.is_empty());
            }
        }
        assert_eq!(MOB_EFFECTS[0].name, "speed");
        assert_eq!(MOB_EFFECTS[9].name, "regeneration");
    }

    #[test]
    fn varints_and_strings_read_back() {
        let bytes = [3u8, b'a', b'b', b'c', 0xac, 0x02];
        let mut r = &bytes[..];
        assert_eq!(read_string(&mut r).as_deref(), Some("abc"));
        assert_eq!(read_varint(&mut r), Some(300));
    }
}
