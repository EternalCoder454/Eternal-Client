//! Shared pieces for container screens (survival inventory, crafting table,
//! furnace): the click/drag gesture state machine and per-frame slot drawing.

use std::collections::HashMap;
use std::time::Instant;

use eternal_bake::item_model::ItemHolder;
use eternal_game::player::click::{
    ClickOperation, CloneClick, PickupAllClick, PickupClick, QuickCraftClick, QuickCraftKind,
    QuickCraftStatus, QuickMoveClick, SwapClick, ThrowClick,
};
use eternal_game::player::menu_click::{self, ContainerKind};
use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use pomme_item::ItemStack;

use super::common::{
    FONT_SIZE, SLOT_LABEL_COLOR, SLOT_SIZE, SLOT_STRIDE, WHITE, gui_centered, hit_test,
    push_gradient_overlay, push_item_icon,
};

const DOUBLE_CLICK_MS: u128 = 250;

/// Active click-drag: which button, and the slots covered so far.
pub type DragState = (QuickCraftKind, Vec<u16>);

/// What a container screen's frame produced.
pub struct ContainerResult {
    pub clicked_outside: bool,
    /// Container-click operations to send this frame (usually 0-1; a drag
    /// release emits a start/add.../end sequence).
    pub ops: Vec<ClickOperation>,
    /// Menu button clicked this frame (`ServerboundContainerButtonClick`),
    /// e.g. an enchantment option.
    pub button: Option<u32>,
    /// Slot under the cursor this frame, for bundle mouse actions/tooltips.
    pub hovered: Option<u16>,
    /// The screen asks for the hand cursor this frame (vanilla
    /// `requestCursor(CursorTypes.POINTING_HAND)`).
    pub pointer: bool,
}

/// Input for a container screen this frame.
pub struct ContainerInput {
    pub left_pressed: bool,
    pub right_pressed: bool,
    pub middle_pressed: bool,
    /// Any mouse button pressed this frame.
    pub mouse_pressed: bool,
    /// Any mouse button released this frame.
    pub mouse_released: bool,
    pub left_held: bool,
    pub right_held: bool,
    /// The pick-block button (middle mouse) held: creative's fill drag.
    pub middle_held: bool,
    /// The player is in creative, where a middle drag fills slots.
    pub creative: bool,
    /// The cursor moved this frame, which is when vanilla `mouseDragged`
    /// runs.
    pub cursor_moved: bool,
    pub shift: bool,
    /// Hotbar digit pressed this frame (vanilla `keyHotbarSlots` swap).
    pub hotbar_swap: Option<u8>,
    /// F pressed: swap the hovered slot with the offhand.
    pub swap_offhand: bool,
    /// Q pressed: throw from the hovered slot.
    pub throw: bool,
    /// Ctrl held with Q: throw the whole stack.
    pub throw_all: bool,
}

/// The centered container panel's placement on screen.
pub struct Panel {
    pub scale: f32,
    pub ox: f32,
    pub oy: f32,
    pub w: f32,
    pub h: f32,
}

impl Panel {
    pub fn contains(&self, cursor: (f32, f32)) -> bool {
        hit_test(cursor, [self.ox, self.oy, self.w, self.h])
    }

    /// A GUI-unit `[x, y, w, h]` in screen pixels.
    pub fn rect(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let s = self.scale;
        [self.ox + x * s, self.oy + y * s, w * s, h * s]
    }

    /// Whether the GUI-unit `rect` holds `cursor`.
    pub fn holds(&self, cursor: (f32, f32), rect: [f32; 4]) -> bool {
        hit_test(cursor, self.rect(rect))
    }

    /// The player inventory's label (vanilla `playerInventoryTitle`) at
    /// GUI-unit height `y`.
    pub fn inventory_label(&self, elements: &mut Vec<MenuElement>, y: f32) {
        self.inventory_label_at(elements, 8.0, y);
    }

    /// The same at a screen's own `inventoryLabelX`.
    pub fn inventory_label_at(&self, elements: &mut Vec<MenuElement>, x: f32, y: f32) {
        let title = eternal_text::lang::translate("container.inventory").unwrap_or("Inventory");
        self.label(elements, x, y, title);
    }

    /// A dark, unshadowed menu label at GUI-unit position.
    pub fn label(&self, elements: &mut Vec<MenuElement>, x: f32, y: f32, text: &str) {
        let [x, y, _, _] = self.rect([x, y, 0.0, 0.0]);
        // Eternal: the open screen's title in its own fonts and colours.
        if let Some(spans) = styled_title(text) {
            elements.push(MenuElement::TextSpans {
                x,
                y,
                spans,
                scale: FONT_SIZE * self.scale,
                centered: false,
            });
            return;
        }
        elements.push(MenuElement::TextFlat {
            x,
            y,
            text: text.into(),
            scale: FONT_SIZE * self.scale,
            color: SLOT_LABEL_COLOR,
        });
    }

    /// An untinted sprite at a GUI-unit rectangle.
    pub fn image(
        &self,
        elements: &mut Vec<MenuElement>,
        sprite: SpriteId,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        self.faded_image(elements, sprite, [x, y, w, h], 1.0);
    }

    /// A sprite at a GUI-unit `[x, y, w, h]`, drawn at `alpha`.
    pub fn faded_image(
        &self,
        elements: &mut Vec<MenuElement>,
        sprite: SpriteId,
        rect: [f32; 4],
        alpha: f32,
    ) {
        let [x, y, w, h] = self.rect(rect);
        elements.push(MenuElement::Image {
            x,
            y,
            w,
            h,
            sprite,
            tint: [1.0, 1.0, 1.0, alpha],
        });
    }

    /// Vanilla `AbstractContainerScreen.isHovering`: the GUI-unit rectangle
    /// grown a unit on each side holds `cursor`.
    pub fn is_hovering(&self, cursor: (f32, f32), [x, y, w, h]: [f32; 4]) -> bool {
        let gx = (cursor.0 - self.ox) / self.scale;
        let gy = (cursor.1 - self.oy) / self.scale;
        gx >= x - 1.0 && gx < x + w + 1.0 && gy >= y - 1.0 && gy < y + h + 1.0
    }
}

/// The GUI scale a `panel_w`×`panel_h` panel draws at: `gs`, shrunk to fit.
pub fn panel_scale(screen_w: f32, screen_h: f32, gs: f32, panel_w: f32, panel_h: f32) -> f32 {
    gs.min(screen_w / panel_w).min(screen_h / panel_h)
}

/// Vanilla `Screen.extractTransparentBackground`, the dimming behind in-game
/// screens.
pub fn push_transparent_background(elements: &mut Vec<MenuElement>, screen_w: f32, screen_h: f32) {
    push_gradient_overlay(
        elements,
        screen_w,
        screen_h,
        eternal_text::text::argb32(0xC010_1010),
        eternal_text::text::argb32(0xD010_1010),
    );
}

/// The dimmed backdrop and the centered panel placement for a `panel_w` x
/// `panel_h` (GUI units) container, without a background sprite.
pub fn push_backdrop(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    panel_w: f32,
    panel_h: f32,
) -> Panel {
    push_transparent_background(elements, screen_w, screen_h);
    panel_at(screen_w, screen_h, gs, panel_w, panel_h, 0.0)
}

/// The placement of a `panel_w` x `panel_h` (GUI units) panel, centered and
/// then shifted `x_offset` GUI units right.
pub fn panel_at(
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    panel_w: f32,
    panel_h: f32,
    x_offset: f32,
) -> Panel {
    let scale = panel_scale(screen_w, screen_h, gs, panel_w, panel_h);
    let w = panel_w * scale;
    let h = panel_h * scale;
    let panel = Panel {
        scale,
        ox: gui_centered(screen_w, panel_w, scale) + x_offset * scale,
        oy: gui_centered(screen_h, panel_h, scale),
        w,
        h,
    };
    // Eternal: for the harness's `cursor_in_panel`; the last panel placed
    // is the container's (a crafting grid's panel comes after none).
    #[cfg(feature = "test-harness")]
    super::harness_buttons::note(
        &format!("panel@{scale}"),
        [panel.ox, panel.oy, panel.w, panel.h],
    );
    panel
}

/// A centred title's x on the 176-wide panel: vanilla
/// `(imageWidth - font.width(title)) / 2`.
pub fn centred_title_x(title: &str, text_width_fn: &dyn Fn(&str, f32) -> f32) -> f32 {
    ((176.0 - text_width_fn(title, FONT_SIZE)) / 2.0).floor()
}

/// The dimmed backdrop and the centered 176 x `panel_h` container background
/// sprite.
pub fn push_panel(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    panel_h: f32,
    sprite: SpriteId,
) -> Panel {
    push_panel_offset(elements, screen_w, screen_h, gs, panel_h, sprite, 0.0)
}

/// Container panel with a horizontal GUI-unit offset from the normal centered
/// position. Vanilla recipe-book screens shift the main 176-wide panel by 77
/// GUI units when the book is open on a wide screen.
pub fn push_panel_offset(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    panel_h: f32,
    sprite: SpriteId,
    x_offset: f32,
) -> Panel {
    push_transparent_background(elements, screen_w, screen_h);
    let panel = panel_at(screen_w, screen_h, gs, 176.0, panel_h, x_offset);
    panel.image(elements, sprite, 0.0, 0.0, 176.0, panel_h);
    panel
}

/// A sprite scissored to a sub-rectangle, both `[x, y, w, h]` in GUI units.
pub fn push_clipped_sprite(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    sprite: SpriteId,
    rect: [f32; 4],
    clip: [f32; 4],
) {
    let s = panel.scale;
    elements.push(MenuElement::ScissorPush {
        x: panel.ox + clip[0] * s,
        y: panel.oy + clip[1] * s,
        w: clip[2] * s,
        h: clip[3] * s,
    });
    panel.image(elements, sprite, rect[0], rect[1], rect[2], rect[3]);
    elements.push(MenuElement::ScissorPop);
}

/// Per-frame slot drawing context: positions slots in GUI units, substitutes
/// the live drag preview, and accumulates the hovered slot.
pub struct SlotCtx<'e> {
    elements: &'e mut Vec<MenuElement>,
    scale: f32,
    ox: f32,
    oy: f32,
    cursor: (f32, f32),
    /// What each drag-covered slot would receive and the remainder left on the
    /// cursor. Read-only; the real change happens on release.
    preview: Option<(HashMap<u16, ItemStack>, ItemStack)>,
    /// A one-slot drag's slot, which vanilla `extractSlot` leaves undrawn.
    hidden: Option<u16>,
    hovered: Option<u16>,
}

impl<'e> SlotCtx<'e> {
    pub fn new(
        elements: &'e mut Vec<MenuElement>,
        panel: &Panel,
        cursor: (f32, f32),
        kind: ContainerKind,
        slots: &[ItemStack],
        cursor_item: &ItemStack,
        drag: &Option<DragState>,
    ) -> Self {
        // Vanilla previews a drag only once it covers two slots.
        let (preview, hidden) = match drag {
            Some((_, covered)) if covered.len() == 1 => (None, Some(covered[0])),
            Some((drag_kind, covered)) if covered.len() > 1 => {
                let (changed, remainder) =
                    menu_click::drag_distribution(kind, slots, cursor_item, drag_kind, covered);
                (Some((changed.into_iter().collect(), remainder)), None)
            }
            _ => (None, None),
        };
        // Eternal: where the search box goes, and a fresh hotbar map.
        super::item_extras::note_panel(panel.ox, panel.oy, panel.w, panel.scale);
        Self {
            elements,
            scale: panel.scale,
            ox: panel.ox,
            oy: panel.oy,
            cursor,
            preview,
            hidden,
            hovered: None,
        }
    }

    /// Draws a slot at GUI-unit position (x, y), recording it as hovered when
    /// the cursor is over it.
    pub fn slot(&mut self, x: f32, y: f32, item: &ItemStack, empty: Option<SpriteId>, num: u16) {
        self.slot_with_owner(x, y, item, empty, num, Some(ItemHolder::RIGHT_HANDED));
    }

    /// Vanilla's `fakeItem` path: the icon has no LivingEntity owner, so
    /// `minecraft:team` tint sources use their configured default.
    pub fn fake_slot(
        &mut self,
        x: f32,
        y: f32,
        item: &ItemStack,
        empty: Option<SpriteId>,
        num: u16,
    ) {
        self.slot_with_owner(x, y, item, empty, num, None);
    }

    fn slot_with_owner(
        &mut self,
        x: f32,
        y: f32,
        item: &ItemStack,
        empty: Option<SpriteId>,
        num: u16,
        owner: Option<ItemHolder>,
    ) {
        let (px, py, hovered) = self.place(x, y, num);
        let (shown, empty) = if self.hidden == Some(num) {
            (&ItemStack::Empty, None)
        } else {
            let shown = self
                .preview
                .as_ref()
                .and_then(|(m, _)| m.get(&num))
                .unwrap_or(item);
            (shown, empty)
        };
        super::common::push_slot_contents(
            self.elements,
            px,
            py,
            SLOT_SIZE * self.scale,
            self.scale,
            hovered,
            shown,
            empty,
            owner,
        );
        // Eternal: search dimming and lock marks.
        let size = SLOT_SIZE * self.scale;
        super::item_extras::slot_drawn(self.elements, [px, py, size, size], shown, num);
    }

    /// A slot drawn as an 18x18 `sprite` over its frame instead of its item
    /// (vanilla `CrafterScreen.extractDisabledSlot`), highlighted as usual.
    pub fn sprite_slot(&mut self, x: f32, y: f32, sprite: SpriteId, num: u16) {
        let (px, py, hovered) = self.place(x, y, num);
        let s = self.scale;
        super::common::push_highlighted(self.elements, px, py, s, hovered, |elements| {
            elements.push(MenuElement::Image {
                x: px - s,
                y: py - s,
                w: 18.0 * s,
                h: 18.0 * s,
                sprite,
                tint: WHITE,
            });
        });
    }

    /// A fake-item slot vanilla never highlights (`isHighlightable` false,
    /// the crafter's `NonInteractiveResultSlot`); hovering still counts.
    pub fn unhighlighted_fake_slot(&mut self, x: f32, y: f32, item: &ItemStack, num: u16) {
        let (px, py, _) = self.place(x, y, num);
        if let ItemStack::Present(data) = item {
            super::common::push_item_icon_with_owner(
                self.elements,
                px,
                py,
                SLOT_SIZE * self.scale,
                self.scale,
                data,
                None,
            );
        }
    }

    /// A slot's screen position from GUI units, recording it as hovered when
    /// the cursor is over it.
    fn place(&mut self, x: f32, y: f32, num: u16) -> (f32, f32, bool) {
        let px = self.ox + x * self.scale;
        let py = self.oy + y * self.scale;
        let hovered =
            super::common::slot_hovered(self.cursor, px, py, SLOT_SIZE * self.scale, self.scale);
        if hovered {
            self.hovered = self.hovered.or(Some(num));
        }
        // Eternal: for the harness's `cursor_to_slot`.
        #[cfg(feature = "test-harness")]
        {
            let size = SLOT_SIZE * self.scale;
            super::harness_buttons::note(&format!("slot:{num}"), [px, py, size, size]);
        }
        (px, py, hovered)
    }

    /// The three main-inventory rows starting at GUI-unit `main_y` and the
    /// hotbar 58 below, reading container slots starting at the given bases.
    pub fn player_rows(
        &mut self,
        slots: &[ItemStack],
        main_base: u16,
        hotbar_base: u16,
        main_y: f32,
    ) {
        self.player_rows_at(slots, main_base, hotbar_base, 8.0, main_y);
    }

    /// [`Self::player_rows`] with its left edge at GUI-unit `x`.
    pub fn player_rows_at(
        &mut self,
        slots: &[ItemStack],
        main_base: u16,
        hotbar_base: u16,
        x: f32,
        main_y: f32,
    ) {
        for row in 0..3u16 {
            for col in 0..9u16 {
                let num = main_base + row * 9 + col;
                let item = slots.get(num as usize).unwrap_or(&ItemStack::Empty);
                self.slot(
                    x + col as f32 * SLOT_STRIDE,
                    main_y + row as f32 * SLOT_STRIDE,
                    item,
                    None,
                    num,
                );
            }
        }
        for col in 0..9u16 {
            let num = hotbar_base + col;
            let item = slots.get(num as usize).unwrap_or(&ItemStack::Empty);
            // Eternal: hotbar slots can be locked.
            super::item_extras::note_hotbar(num, col as u8);
            self.slot(x + col as f32 * SLOT_STRIDE, main_y + 58.0, item, None, num);
        }
    }

    /// Ends slot drawing: the hovered slot, and the stack that should ride the
    /// cursor (the un-distributed drag remainder while dragging).
    pub fn finish(self, cursor_item: &ItemStack) -> (Option<u16>, ItemStack) {
        let shown = self
            .preview
            .map(|(_, r)| r)
            .unwrap_or_else(|| cursor_item.clone());
        (self.hovered, shown)
    }
}

/// The carried stack rides the cursor, on top of everything.
pub fn push_cursor_stack(
    elements: &mut Vec<MenuElement>,
    cursor: (f32, f32),
    scale: f32,
    item: &ItemStack,
) {
    if let ItemStack::Present(data) = item {
        let size = SLOT_SIZE * scale;
        push_item_icon(
            elements,
            cursor.0 - size / 2.0,
            cursor.1 - size / 2.0,
            size,
            scale,
            data,
        );
    }
}

/// Keyboard shortcuts on the hovered slot, vanilla
/// `AbstractContainerScreen.keyPressed`: with an empty cursor, F / 1-9 swap it
/// with the offhand / a hotbar slot; over an item, middle-click CLONEs and
/// Q THROWs (Ctrl = whole stack).
fn resolve_key_ops(
    input: &ContainerInput,
    hovered: Option<u16>,
    slots: &[ItemStack],
    cursor_item: &ItemStack,
) -> Vec<ClickOperation> {
    let mut ops = Vec::new();
    let Some(slot) = hovered else {
        return ops;
    };
    if cursor_item.is_empty() {
        if input.swap_offhand {
            ops.push(ClickOperation::Swap(SwapClick {
                source_slot: slot,
                target_slot: 40,
            }));
        } else if let Some(i) = input.hotbar_swap {
            ops.push(ClickOperation::Swap(SwapClick {
                source_slot: slot,
                target_slot: i,
            }));
        }
    }
    if slots.get(slot as usize).is_some_and(ItemStack::is_present) {
        // Carrying in creative, the middle press starts a fill drag instead.
        if input.middle_pressed && !(input.creative && cursor_item.is_present()) {
            ops.push(ClickOperation::Clone(CloneClick { slot }));
        } else if input.throw {
            ops.push(ClickOperation::Throw(if input.throw_all {
                ThrowClick::All { slot }
            } else {
                ThrowClick::Single { slot }
            }));
        }
    }
    ops
}

/// The frame's gesture as a [`ContainerResult`], for screens without menu
/// buttons.
#[allow(clippy::too_many_arguments)]
pub fn gesture_result(
    input: &ContainerInput,
    hovered: Option<u16>,
    panel: &Panel,
    cursor: (f32, f32),
    kind: ContainerKind,
    slots: &[ItemStack],
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
) -> ContainerResult {
    let (ops, clicked_outside) = resolve_gesture(
        input,
        hovered,
        panel,
        cursor,
        kind,
        slots,
        cursor_item,
        drag,
        last_click,
    );
    ContainerResult {
        clicked_outside,
        ops,
        button: None,
        hovered,
        pointer: false,
    }
}

/// Turns this frame's input + hover into container-click operations, driving
/// the drag state machine. The server applies and resyncs, so no local
/// prediction. Returns the ops and whether an empty-handed click landed
/// outside the panel (a close request).
#[allow(clippy::too_many_arguments)]
pub fn resolve_gesture(
    input: &ContainerInput,
    hovered: Option<u16>,
    panel: &Panel,
    cursor: (f32, f32),
    kind: ContainerKind,
    slots: &[ItemStack],
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
) -> (Vec<ClickOperation>, bool) {
    let carrying = cursor_item.is_present();
    let outside = !panel.contains(cursor);
    let mut ops = resolve_key_ops(input, hovered, slots, cursor_item);
    // Eternal: a shift-drag moves each slot it passes over.
    ops.extend(super::shift_sweep::step(input, hovered, slots));
    // Eternal: a Mouse Tweaks drag under way (`mouse_tweaks.rs`).
    if let Some(tweak) =
        super::mouse_tweaks::step(input, hovered, kind, slots, cursor_item, outside)
    {
        ops.extend(tweak);
        return (ops, false);
    }

    if let Some(active) = drag {
        if extend_drag(active, input, hovered, kind, slots, cursor_item) {
            return (ops, false);
        }
        let (drag_kind, covered) = active;
        // Released: any covered slot sends the drag (vanilla
        // `quickCraftToSlots`; the server makes a one-slot drag a click), none
        // falls back to a click wherever the cursor is now (vanilla
        // `mouseReleased`, -999 outside).
        let drag_kind = *drag_kind;
        let covered = std::mem::take(covered);
        *drag = None;
        if !covered.is_empty() {
            ops.push(quick_craft(&drag_kind, QuickCraftStatus::Start));
            for s in covered {
                ops.push(quick_craft(&drag_kind, QuickCraftStatus::Add { slot: s }));
            }
            ops.push(quick_craft(&drag_kind, QuickCraftStatus::End));
        } else if carrying && drag_kind != QuickCraftKind::Middle {
            // Vanilla only falls back to a click while still carrying.
            if let Some(s) = hovered {
                ops.push(pickup(&drag_kind, Some(s)));
            } else if outside {
                ops.push(pickup(&drag_kind, None));
            }
        }
        return (ops, false);
    }

    // Vanilla `mouseClicked`: in creative, a middle press while carrying
    // starts a type-2 drag, which fills every slot it covers.
    if input.middle_pressed && input.creative && carrying && !outside && hovered.is_some() {
        let mut started = (QuickCraftKind::Middle, Vec::new());
        extend_drag(&mut started, input, hovered, kind, slots, cursor_item);
        *drag = Some(started);
        return (ops, false);
    }

    if !(input.left_pressed || input.right_pressed) {
        return (ops, false);
    }
    let click_kind = if input.left_pressed {
        QuickCraftKind::Left
    } else {
        QuickCraftKind::Right
    };

    if outside {
        // Outside click: drop the cursor stack, else request a close.
        // TODO: vanilla keeps the screen open and sends a THROW click at
        // slot -999 even with an empty cursor (`AbstractContainerScreen.
        // mouseClicked`); changing it needs a Peel capture.
        if carrying {
            ops.push(pickup(&click_kind, None));
            return (ops, false);
        }
        return (ops, input.left_pressed);
    }

    let Some(slot) = hovered else {
        // Panel background: no-op, but a carrying press still enters the drag
        // state machine like vanilla (with no slots covered yet).
        if carrying {
            *drag = Some((click_kind, Vec::new()));
        }
        return (ops, false);
    };

    // Timing-based like vanilla; the server only gathers if it has a cursor
    // item (avoids depending on the round-trip-lagged local carried state).
    let double =
        input.left_pressed && double_click(last_click, slot) && kind.can_take_for_pick_all(slot);

    if input.shift {
        // Vanilla `AbstractContainerScreen.mouseReleased`: holding Shift and
        // double-clicking a slot while carrying an item moves every matching
        // stack across the inventory (e.g., pick up a potato, hover another
        // potato, Shift + double-click to send all potatoes to the other side).
        if double && carrying {
            for (idx, stack) in slots.iter().enumerate() {
                let target = idx as u16;
                if target != slot
                    && stack.is_present()
                    && super::item_extras::same_item(stack, cursor_item)
                    && !super::item_extras::slot_locked(target)
                    && kind.can_take_for_pick_all(target)
                {
                    ops.push(ClickOperation::QuickMove(QuickMoveClick::Left {
                        slot: target,
                    }));
                }
            }
        } else {
            super::shift_sweep::start(click_kind, slot);
            ops.push(ClickOperation::QuickMove(match click_kind {
                QuickCraftKind::Left => QuickMoveClick::Left { slot },
                _ => QuickMoveClick::Right { slot },
            }));
        }
    } else if double {
        // Vanilla `mouseClicked` still sends the press's PICKUP when nothing is
        // carried (the crafter toggles a slot on it), then `mouseReleased`
        // gathers; carrying, the press starts a drag that sends nothing.
        if !carrying {
            ops.push(pickup(&click_kind, Some(slot)));
        }
        ops.push(ClickOperation::PickupAll(PickupAllClick { slot }));
    } else if carrying
        && let Some(tweak) =
            super::mouse_tweaks::start_carrying(click_kind, slot, kind, slots, cursor_item)
    {
        // Eternal: Mouse Tweaks takes the press instead of a vanilla drag.
        ops.extend(tweak);
    } else if !carrying
        && input.left_pressed
        && let Some(tweak) = super::mouse_tweaks::start_empty(slot, kind, slots)
    {
        // Eternal: More Mouse Tweaks' Alt-click drop.
        ops.extend(tweak);
    } else if carrying {
        // Vanilla `mouseClicked` starts the drag with no slots; its
        // `mouseDragged` runs later in the same frame, so a press while the
        // cursor moves covers the slot at once.
        let mut started = (click_kind, Vec::new());
        extend_drag(&mut started, input, hovered, kind, slots, cursor_item);
        *drag = Some(started);
    } else {
        ops.push(pickup(&click_kind, Some(slot)));
    }
    (ops, false)
}

/// Vanilla `mouseDragged`: on a frame the cursor moved with the drag's button
/// held, the hovered slot joins it if eligible and items remain to share, so
/// the slot set (and split) equals the server's. Returns whether the button
/// is still held.
fn extend_drag(
    drag: &mut DragState,
    input: &ContainerInput,
    hovered: Option<u16>,
    kind: ContainerKind,
    slots: &[ItemStack],
    cursor_item: &ItemStack,
) -> bool {
    let (drag_kind, covered) = drag;
    let held = match drag_kind {
        QuickCraftKind::Left => input.left_held,
        QuickCraftKind::Right => input.right_held,
        QuickCraftKind::Middle => input.middle_held,
    };
    // A fill drag gives each slot its own stack, so any count covers any
    // number of slots.
    let enough =
        *drag_kind == QuickCraftKind::Middle || (cursor_item.count() as usize) > covered.len();
    if held
        && input.cursor_moved
        && let Some(slot) = hovered
        && !covered.contains(&slot)
        && enough
        && menu_click::drag_slot_eligible(kind, slots, cursor_item, slot)
    {
        covered.push(slot);
    }
    held
}

/// Whether a left click on `slot` follows one on it within the double-click
/// time. Vanilla `MouseHandler` times every click from the one before, so
/// this click is kept for the next and a third fast click is a double too.
pub fn double_click(last_click: &mut Option<(u16, Instant)>, slot: u16) -> bool {
    let double = matches!(last_click, Some((s, t)) if *s == slot && t.elapsed().as_millis() <= DOUBLE_CLICK_MS);
    *last_click = Some((slot, Instant::now()));
    double
}

fn pickup(kind: &QuickCraftKind, slot: Option<u16>) -> ClickOperation {
    ClickOperation::Pickup(match kind {
        QuickCraftKind::Left => PickupClick::Left { slot },
        _ => PickupClick::Right { slot },
    })
}

fn quick_craft(kind: &QuickCraftKind, status: QuickCraftStatus) -> ClickOperation {
    ClickOperation::QuickCraft(QuickCraftClick {
        kind: *kind,
        status,
    })
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;

    const PANEL: Panel = Panel {
        scale: 1.0,
        ox: 0.0,
        oy: 0.0,
        w: 176.0,
        h: 166.0,
    };

    /// The left button pressed this frame, held, or neither.
    fn left(pressed: bool, held: bool, cursor_moved: bool) -> ContainerInput {
        ContainerInput {
            left_pressed: pressed,
            right_pressed: false,
            middle_pressed: false,
            mouse_pressed: pressed,
            mouse_released: false,
            left_held: held,
            right_held: false,
            middle_held: false,
            creative: false,
            cursor_moved,
            shift: false,
            hotbar_swap: None,
            swap_offhand: false,
            throw: false,
            throw_all: false,
        }
    }

    /// The clicks sent for a press on `slot` straight after one, and for its
    /// release, and the time kept for the next click.
    fn double_click_ops(
        kind: ContainerKind,
        slot: u16,
        cursor_item: &ItemStack,
    ) -> (
        Vec<ClickOperation>,
        Vec<ClickOperation>,
        Option<(u16, Instant)>,
    ) {
        let slots = vec![ItemStack::Empty; kind.slot_count()];
        let mut drag = None;
        let mut last_click = Some((slot, Instant::now()));
        let [press, release] = [true, false].map(|down| {
            resolve_gesture(
                &left(down, down, false),
                Some(slot),
                &PANEL,
                (10.0, 10.0),
                kind,
                &slots,
                cursor_item,
                &mut drag,
                &mut last_click,
            )
            .0
        });
        (press, release, last_click)
    }

    /// Eternal: a shift-click held and dragged moves each filled slot the
    /// cursor passes over once, and stops with the button.
    #[test]
    fn a_shift_drag_quick_moves_each_slot_it_passes() {
        let kind = ContainerKind::Chest { rows: 3 };
        let mut slots = vec![ItemStack::Empty; kind.slot_count()];
        for slot in [0, 1, 3] {
            slots[slot] = ItemStack::new(ItemKind::Cobblestone, 16);
        }
        let (mut drag, mut last_click) = (None, None);
        let mut frame = |pressed: bool, held: bool, hovered: u16| {
            let input = ContainerInput {
                shift: true,
                ..left(pressed, held, true)
            };
            resolve_gesture(
                &input,
                Some(hovered),
                &PANEL,
                (10.0, 10.0),
                kind,
                &slots,
                &ItemStack::Empty,
                &mut drag,
                &mut last_click,
            )
            .0
        };
        let moved = |ops: Vec<ClickOperation>| -> Vec<u16> {
            ops.into_iter()
                .map(|op| match op {
                    ClickOperation::QuickMove(QuickMoveClick::Left { slot }) => slot,
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(moved(frame(true, true, 0)), [0]);
        assert_eq!(moved(frame(false, true, 0)), [] as [u16; 0]);
        assert_eq!(moved(frame(false, true, 1)), [1]);
        // Empty slots are passed over; slots already moved aren't moved again.
        assert_eq!(moved(frame(false, true, 2)), [] as [u16; 0]);
        assert_eq!(moved(frame(false, true, 0)), [] as [u16; 0]);
        assert_eq!(moved(frame(false, true, 3)), [3]);
        // Released: done.
        assert_eq!(moved(frame(false, false, 3)), [] as [u16; 0]);
        assert!(frame(false, true, 1).is_empty());
    }

    #[test]
    fn shift_double_click_while_carrying_quick_moves_all_matching_stacks() {
        let kind = ContainerKind::Chest { rows: 3 };
        let mut slots = vec![ItemStack::Empty; kind.slot_count()];
        let potato = ItemStack::new(ItemKind::Potato, 64);
        let carrot = ItemStack::new(ItemKind::Carrot, 64);
        // Chest slots 0, 2, 5 have potatoes; slot 1 has carrots; player inv slot 30 has potatoes.
        slots[0] = potato.clone();
        slots[1] = carrot;
        slots[2] = potato.clone();
        slots[5] = potato.clone();
        slots[30] = potato.clone();
        let mut drag = None;
        let mut last_click = None;
        let mut shift_left = left(true, true, false);
        shift_left.shift = true;
        // First Shift+click on slot 0 quick-moves slot 0.
        let first = resolve_gesture(
            &shift_left,
            Some(0),
            &PANEL,
            (10.0, 10.0),
            kind,
            &slots,
            &potato,
            &mut drag,
            &mut last_click,
        )
        .0;
        assert!(matches!(
            first.as_slice(),
            [ClickOperation::QuickMove(QuickMoveClick::Left { slot: 0 })]
        ));
        // Second Shift+click on slot 0 within DOUBLE_CLICK_MS quick-moves every
        // other matching potato stack (skipping carrots and already-moved slot 0).
        let second = resolve_gesture(
            &shift_left,
            Some(0),
            &PANEL,
            (10.0, 10.0),
            kind,
            &slots,
            &potato,
            &mut drag,
            &mut last_click,
        )
        .0;
        let moved: Vec<u16> = second
            .into_iter()
            .map(|op| match op {
                ClickOperation::QuickMove(QuickMoveClick::Left { slot }) => slot,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(moved, vec![2, 5, 30]);
    }

    #[test]
    fn an_empty_handed_double_click_still_sends_the_press_pickup() {
        let (press, release, _) =
            double_click_ops(ContainerKind::Crafter { disabled: 0 }, 4, &ItemStack::Empty);
        assert!(matches!(
            press.as_slice(),
            [
                ClickOperation::Pickup(PickupClick::Left { slot: Some(4) }),
                ClickOperation::PickupAll(PickupAllClick { slot: 4 }),
            ]
        ));
        assert!(release.is_empty());
    }

    #[test]
    fn a_double_click_on_a_crafting_result_is_a_plain_click() {
        let planks = ItemStack::new(ItemKind::OakPlanks, 4);
        for kind in [ContainerKind::Player, ContainerKind::CraftingTable] {
            let (press, release, _) = double_click_ops(kind, 0, &ItemStack::Empty);
            assert!(matches!(
                press.as_slice(),
                [ClickOperation::Pickup(PickupClick::Left { slot: Some(0) })]
            ));
            assert!(release.is_empty());

            // Carrying the last craft, the click goes out on the release.
            let (press, release, _) = double_click_ops(kind, 0, &planks);
            assert!(press.is_empty());
            assert!(matches!(
                release.as_slice(),
                [ClickOperation::Pickup(PickupClick::Left { slot: Some(0) })]
            ));

            let (press, _, _) = double_click_ops(kind, 1, &planks);
            assert!(matches!(press.as_slice(), [ClickOperation::PickupAll(_)]));
        }
    }

    #[test]
    fn a_double_click_times_the_click_after_it() {
        let (_, _, last_click) = double_click_ops(ContainerKind::Furnace, 4, &ItemStack::Empty);
        assert!(matches!(last_click, Some((4, _))));
    }

    /// 16 cobblestone carried over an empty player inventory.
    fn carrying() -> (Vec<ItemStack>, ItemStack) {
        (
            vec![ItemStack::Empty; ContainerKind::Player.slot_count()],
            ItemStack::new(ItemKind::Cobblestone, 16),
        )
    }

    /// One frame of `input` with the cursor over `slot`, carrying.
    fn drag_frame(
        input: ContainerInput,
        slot: u16,
        drag: &mut Option<DragState>,
    ) -> Vec<ClickOperation> {
        let (slots, carried) = carrying();
        resolve_gesture(
            &input,
            Some(slot),
            &PANEL,
            (10.0, 10.0),
            ContainerKind::Player,
            &slots,
            &carried,
            drag,
            &mut None,
        )
        .0
    }

    /// Whether `drag` draws a preview, and the slot it leaves undrawn.
    fn drawn(drag: &Option<DragState>) -> (bool, Option<u16>) {
        let (slots, carried) = carrying();
        let mut elements = Vec::new();
        let ctx = SlotCtx::new(
            &mut elements,
            &PANEL,
            (10.0, 10.0),
            ContainerKind::Player,
            &slots,
            &carried,
            drag,
        );
        (ctx.preview.is_some(), ctx.hidden)
    }

    /// Vanilla `mouseClicked` starts a carrying drag with no slots, and
    /// `mouseDragged` adds the hovered slot only when the cursor moves, so a
    /// press held still on one slot previews nothing.
    #[test]
    fn a_drag_covers_a_slot_only_once_the_cursor_moves() {
        let mut drag = None;
        assert!(drag_frame(left(true, true, false), 9, &mut drag).is_empty());
        assert!(drag_frame(left(false, true, false), 9, &mut drag).is_empty());
        assert!(matches!(&drag, Some((_, covered)) if covered.is_empty()));
        assert_eq!(drawn(&drag), (false, None));

        drag_frame(left(false, true, true), 9, &mut drag);
        assert_eq!(drawn(&drag), (false, Some(9)));

        drag_frame(left(false, true, true), 10, &mut drag);
        assert_eq!(drawn(&drag), (true, None));
    }

    /// Vanilla runs `mouseDragged` after the frame's press, so a press while
    /// the cursor moves covers its slot at once, and a press released in the
    /// same frame covers nothing.
    #[test]
    fn a_press_while_moving_covers_its_slot() {
        let mut drag = None;
        drag_frame(left(true, true, true), 9, &mut drag);
        assert!(matches!(&drag, Some((_, covered)) if covered == &[9]));

        let mut drag = None;
        drag_frame(left(true, false, true), 9, &mut drag);
        assert!(matches!(&drag, Some((_, covered)) if covered.is_empty()));
    }

    /// Vanilla `quickCraftToSlots` sends any covered drag, one slot too; the
    /// server makes that a click.
    #[test]
    fn a_one_slot_drag_is_sent_as_a_drag() {
        let mut drag = Some((QuickCraftKind::Left, vec![9]));
        let ops = drag_frame(left(false, false, false), 9, &mut drag);
        assert!(matches!(
            ops.as_slice(),
            [
                ClickOperation::QuickCraft(QuickCraftClick {
                    status: QuickCraftStatus::Start,
                    ..
                }),
                ClickOperation::QuickCraft(QuickCraftClick {
                    status: QuickCraftStatus::Add { slot: 9 },
                    ..
                }),
                ClickOperation::QuickCraft(QuickCraftClick {
                    status: QuickCraftStatus::End,
                    ..
                }),
            ]
        ));
        assert!(drag.is_none());
    }

    /// The middle button held and the cursor moving, with `creative` set.
    fn middle(pressed: bool, held: bool, creative: bool) -> ContainerInput {
        ContainerInput {
            middle_pressed: pressed,
            middle_held: held,
            creative,
            ..left(false, false, true)
        }
    }

    /// Creative's middle drag covers slots past the carried count and sends
    /// a type-2 drag, which fills each one.
    #[test]
    fn a_creative_middle_drag_fills_every_slot_it_covers() {
        let mut drag = None;
        drag_frame(middle(true, true, true), 9, &mut drag);
        for slot in 10..30 {
            drag_frame(middle(false, true, true), slot, &mut drag);
        }
        let ops = drag_frame(middle(false, false, true), 29, &mut drag);
        let adds = ops
            .iter()
            .filter(|op| {
                matches!(
                    op,
                    ClickOperation::QuickCraft(QuickCraftClick {
                        kind: QuickCraftKind::Middle,
                        status: QuickCraftStatus::Add { .. },
                    })
                )
            })
            .count();
        // 21 slots from a stack of 16: a fill drag isn't limited by count.
        assert_eq!(adds, 21);
        assert!(drag.is_none());
    }

    /// Outside creative the middle button starts no drag.
    #[test]
    fn a_survival_middle_drag_does_nothing() {
        let mut drag = None;
        let ops = drag_frame(middle(true, true, false), 9, &mut drag);
        assert!(drag.is_none());
        assert!(
            !ops.iter()
                .any(|op| matches!(op, ClickOperation::QuickCraft(_)))
        );
    }
}

thread_local! {
    /// Eternal: the open screen's title, plain and styled, when its styling
    /// matters (see [`set_styled_title`]).
    static STYLED_TITLE: std::cell::RefCell<Option<(String, Vec<eternal_text::text_span::TextSpan>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Eternal: keeps a screen title's styled runs when they draw differently
/// from the plain grey label: a font of its own (servers draw whole menu
/// backgrounds with a pack font's glyphs in the title), a colour, or an
/// inline object. Vanilla draws the title component as sent.
pub fn set_styled_title(plain: &str, spans: Vec<eternal_text::text_span::TextSpan>) {
    let styled = spans.iter().any(|span| {
        span.font.is_some()
            || span.inline_object.is_some()
            || span.color != super::common::SLOT_LABEL_COLOR
            || span.bold
            || span.italic
            || span.underline
            || span.strikethrough
            || span.obfuscated
    });
    STYLED_TITLE.with(|title| {
        *title.borrow_mut() = styled.then(|| (plain.to_owned(), spans));
    });
}

/// Eternal: the styled runs for a label reading `plain`, when it is the open
/// screen's styled title.
fn styled_title(plain: &str) -> Option<Vec<eternal_text::text_span::TextSpan>> {
    STYLED_TITLE.with(|title| {
        title
            .borrow()
            .as_ref()
            .filter(|(text, _)| !text.is_empty() && text == plain)
            .map(|(_, spans)| spans.clone())
    })
}
