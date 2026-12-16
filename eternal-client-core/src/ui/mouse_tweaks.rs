//! Eternal: Mouse Tweaks and More Mouse Tweaks, written from the mods'
//! documented behaviour.
//!
//! Every tweak is a short run of ordinary container clicks (left, right,
//! throw) that the player's own mouse input starts: a press, the cursor
//! entering a new slot while a button is held, or a wheel notch. There are
//! no timers and nothing keeps going once the player stops.
//!
//! - RMB drag with an item: one item into each slot the cursor enters (a slot
//!   at most once per drag), including slots that already hold it.
//! - LMB drag with an item: each slot entered that holds the same item is
//!   picked up into the cursor stack, when all of it fits.
//! - Shift-drag with an empty cursor: see `shift_sweep.rs`; this module only
//!   gates it.
//! - Wheel over a slot: one item moves between the container's storage and the
//!   player's inventory per notch.
//! - More Mouse Tweaks: Alt + LMB drops the slot's stack, and dragging with Alt
//!   held drops each slot entered.
//!
//! Locked hotbar slots are never touched.

use std::cell::{Cell, RefCell};
use std::ops::Range;

use eternal_game::player::click::{ClickOperation, PickupClick, QuickCraftKind, ThrowClick};
use eternal_game::player::menu_click::{self, ContainerKind};
use pomme_item::ItemStack;

use super::container::ContainerInput;
use super::item_extras::{max_stack, same_item, slot_locked};

/// Which way the wheel moves items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WheelDirection {
    /// Down pushes an item to the other inventory, up pulls one back.
    #[default]
    Normal,
    /// The other way round.
    Inverted,
    /// Up pushes when the other inventory is above the slot, pulls when it
    /// is below; down is the reverse.
    Positional,
}

impl WheelDirection {
    pub fn from_index(i: u8) -> Self {
        match i {
            1 => Self::Inverted,
            2 => Self::Positional,
            _ => Self::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Inverted => "Inverted",
            Self::Positional => "Position-Aware",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub rmb_drag: bool,
    pub lmb_drag: bool,
    pub shift_drag: bool,
    pub wheel: bool,
    pub wheel_direction: WheelDirection,
    /// Search the other inventory last slot first.
    pub last_first: bool,
    /// More Mouse Tweaks: Alt + click and drag drops stacks.
    pub alt_drop: bool,
    /// Alt is held this frame.
    pub alt_held: bool,
    /// Everything is off (on Hypixel unless the player allowed it).
    pub blocked: bool,
}

impl Settings {
    /// Before the first frame configures it.
    pub const DEFAULT: Self = Self {
        rmb_drag: true,
        lmb_drag: true,
        shift_drag: true,
        wheel: true,
        wheel_direction: WheelDirection::Normal,
        last_first: false,
        alt_drop: true,
        alt_held: false,
        blocked: false,
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Place,
    Pickup,
    Drop,
}

struct Drag {
    kind: QuickCraftKind,
    mode: Mode,
    visited: Vec<u16>,
    /// The slot a left-pickup drag was pressed on, until the cursor leaves
    /// it.
    pressed: Option<u16>,
}

thread_local! {
    static SETTINGS: Cell<Settings> = const { Cell::new(Settings::DEFAULT) };
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
}

/// Sets this frame's settings.
pub fn configure(settings: Settings) {
    SETTINGS.set(settings);
}

fn settings() -> Settings {
    SETTINGS.get()
}

/// Whether the shift-drag sweep is on.
pub fn shift_drag_enabled() -> bool {
    let s = settings();
    s.shift_drag && !s.blocked
}

/// Whether Alt + click drops.
fn alt_held() -> bool {
    let s = settings();
    s.alt_drop && s.alt_held && !s.blocked
}

fn left(slot: u16) -> ClickOperation {
    ClickOperation::Pickup(PickupClick::Left { slot: Some(slot) })
}

fn right(slot: u16) -> ClickOperation {
    ClickOperation::Pickup(PickupClick::Right { slot: Some(slot) })
}

fn room_for_one(slots: &[ItemStack], cursor: &ItemStack, slot: u16) -> bool {
    let held = slots.get(slot as usize).map_or(0, ItemStack::count);
    held < max_stack(cursor)
}

/// A press with an item on the cursor, over `slot`, as the vanilla code
/// would start a drag. `Some` is the clicks to send now, and the vanilla
/// drag must not start; `None` leaves the press to vanilla.
pub fn start_carrying(
    kind: QuickCraftKind,
    slot: u16,
    ck: ContainerKind,
    slots: &[ItemStack],
    cursor: &ItemStack,
) -> Option<Vec<ClickOperation>> {
    let s = settings();
    if s.blocked || slot_locked(slot) {
        return None;
    }
    match kind {
        QuickCraftKind::Right if s.rmb_drag => {
            if !menu_click::drag_slot_eligible(ck, slots, cursor, slot) {
                return None;
            }
            set_drag(kind, Mode::Place, slot);
            Some(if room_for_one(slots, cursor, slot) {
                vec![right(slot)]
            } else {
                Vec::new()
            })
        }
        // The press itself clicks nothing: a plain press and release is the
        // vanilla click, made on release; a drag picks stacks up.
        // Only from a stack of the carried item; a press on anything else
        // keeps vanilla's left-drag spread.
        QuickCraftKind::Left
            if s.lmb_drag
                && slots
                    .get(slot as usize)
                    .is_some_and(|here| same_item(here, cursor)) =>
        {
            set_drag(kind, Mode::Pickup, slot);
            Some(Vec::new())
        }
        _ => None,
    }
}

/// An empty-handed left press over `slot` with Alt held drops its stack and
/// starts dragging drops.
pub fn start_empty(
    slot: u16,
    ck: ContainerKind,
    slots: &[ItemStack],
) -> Option<Vec<ClickOperation>> {
    if !alt_held()
        || slot_locked(slot)
        || !slots.get(slot as usize).is_some_and(ItemStack::is_present)
        || !ck.can_take_for_pick_all(slot)
    {
        return None;
    }
    set_drag(QuickCraftKind::Left, Mode::Drop, slot);
    Some(vec![ClickOperation::Throw(ThrowClick::All { slot })])
}

fn set_drag(kind: QuickCraftKind, mode: Mode, slot: u16) {
    DRAG.with_borrow_mut(|d| {
        *d = Some(Drag {
            kind,
            mode,
            visited: vec![slot],
            pressed: (mode == Mode::Pickup).then_some(slot),
        });
    });
}

/// A frame of a tweak drag. `Some` while one is under way (the vanilla
/// drag must not run), with the clicks this frame makes.
pub fn step(
    input: &ContainerInput,
    hovered: Option<u16>,
    ck: ContainerKind,
    slots: &[ItemStack],
    cursor: &ItemStack,
    outside: bool,
) -> Option<Vec<ClickOperation>> {
    DRAG.with_borrow_mut(|state| {
        let drag = state.as_mut()?;
        let held = match drag.kind {
            QuickCraftKind::Left => input.left_held,
            QuickCraftKind::Right => input.right_held,
            QuickCraftKind::Middle => input.middle_held,
        };
        if !held || settings().blocked {
            // Released without leaving the pressed slot: the vanilla click.
            let click = (!settings().blocked && drag.pressed.is_some() && cursor.is_present())
                .then(|| match hovered {
                    Some(slot) => Some(left(slot)),
                    None if outside => {
                        Some(ClickOperation::Pickup(PickupClick::Left { slot: None }))
                    }
                    None => None,
                })
                .flatten();
            *state = None;
            return click.map(|op| vec![op]);
        }
        let Some(slot) = hovered else {
            return Some(Vec::new());
        };
        if drag.visited.contains(&slot) {
            return Some(Vec::new());
        }
        let ops = match drag.mode {
            Mode::Place => place_step(ck, slots, cursor, slot),
            Mode::Pickup => {
                // Leaving the pressed slot starts the drag, which takes that
                // slot's stack too.
                let mut sim = slots.to_vec();
                let mut hand = cursor.clone();
                let mut ops = Vec::new();
                for next in drag.pressed.take().into_iter().chain([slot]) {
                    let more = pickup_step(ck, &sim, &hand, next);
                    for op in &more {
                        for (num, stack) in menu_click::apply_click(
                            ck,
                            &sim,
                            &mut hand,
                            op,
                            false,
                            &mut menu_click::BundleClick::default(),
                        ) {
                            sim[num as usize] = stack;
                        }
                    }
                    ops.extend(more);
                }
                ops
            }
            Mode::Drop => {
                if !alt_held() {
                    // Paused until Alt is back.
                    return Some(Vec::new());
                }
                drop_step(ck, slots, cursor, slot)
            }
        };
        drag.visited.push(slot);
        Some(ops)
    })
}

fn place_step(
    ck: ContainerKind,
    slots: &[ItemStack],
    cursor: &ItemStack,
    slot: u16,
) -> Vec<ClickOperation> {
    if cursor.is_present()
        && !slot_locked(slot)
        && menu_click::drag_slot_eligible(ck, slots, cursor, slot)
        && room_for_one(slots, cursor, slot)
    {
        vec![right(slot)]
    } else {
        Vec::new()
    }
}

/// Left-click puts the cursor stack into the slot when all of it fits, and a
/// second takes the merged stack back: the cursor ends up holding both.
fn pickup_step(
    ck: ContainerKind,
    slots: &[ItemStack],
    cursor: &ItemStack,
    slot: u16,
) -> Vec<ClickOperation> {
    let Some(here) = slots.get(slot as usize) else {
        return Vec::new();
    };
    if cursor.is_present()
        && here.is_present()
        && !slot_locked(slot)
        && same_item(cursor, here)
        && ck.can_take_for_pick_all(slot)
        && menu_click::drag_slot_eligible(ck, slots, cursor, slot)
        && cursor.count() + here.count() <= max_stack(cursor)
    {
        vec![left(slot), left(slot)]
    } else {
        Vec::new()
    }
}

fn drop_step(
    ck: ContainerKind,
    slots: &[ItemStack],
    cursor: &ItemStack,
    slot: u16,
) -> Vec<ClickOperation> {
    if cursor.is_empty()
        && !slot_locked(slot)
        && slots.get(slot as usize).is_some_and(ItemStack::is_present)
        && ck.can_take_for_pick_all(slot)
    {
        vec![ClickOperation::Throw(ThrowClick::All { slot })]
    } else {
        Vec::new()
    }
}

/// The two inventories the wheel moves between: `above` sits over `below`.
#[derive(Clone, Debug)]
pub struct Sides {
    pub above: Range<u16>,
    pub below: Range<u16>,
}

/// The clicks one wheel scroll of `dy` lines (positive up) over `slot`
/// makes: three per notch, which pick the stack up, put one item down and
/// put the rest back.
pub fn wheel(
    ck: ContainerKind,
    slots: &[ItemStack],
    cursor: &ItemStack,
    slot: u16,
    dy: f32,
    sides: &Sides,
) -> Vec<ClickOperation> {
    let s = settings();
    if s.blocked || !s.wheel || dy == 0.0 || cursor.is_present() || slot_locked(slot) {
        return Vec::new();
    }
    let (other, other_above) = if sides.above.contains(&slot) {
        (&sides.below, false)
    } else if sides.below.contains(&slot) {
        (&sides.above, true)
    } else {
        return Vec::new();
    };
    let up = dy > 0.0;
    let push = match s.wheel_direction {
        WheelDirection::Normal => !up,
        WheelDirection::Inverted => up,
        WheelDirection::Positional => up == other_above,
    };
    let notches = (dy.abs().round() as usize).clamp(1, 8);
    let mut sim = slots.to_vec();
    let mut out = Vec::new();
    for _ in 0..notches {
        let ops = if push {
            push_one(ck, &sim, slot, other, s.last_first)
        } else {
            pull_one(ck, &sim, slot, other, s.last_first)
        };
        if ops.is_empty() {
            break;
        }
        let mut hand = ItemStack::Empty;
        for op in &ops {
            let changed = menu_click::apply_click(
                ck,
                &sim,
                &mut hand,
                op,
                false,
                &mut menu_click::BundleClick::default(),
            );
            for (num, stack) in changed {
                sim[num as usize] = stack;
            }
        }
        out.extend(ops);
    }
    out
}

fn ordered(range: &Range<u16>, last_first: bool) -> Vec<u16> {
    let mut v: Vec<u16> = range.clone().collect();
    if last_first {
        v.reverse();
    }
    v
}

/// One item from `slot` to the other side: onto a matching part stack, else
/// into an empty slot.
fn push_one(
    ck: ContainerKind,
    slots: &[ItemStack],
    slot: u16,
    other: &Range<u16>,
    last_first: bool,
) -> Vec<ClickOperation> {
    let Some(stack) = slots.get(slot as usize).filter(|s| s.is_present()) else {
        return Vec::new();
    };
    let candidates: Vec<u16> = ordered(other, last_first)
        .into_iter()
        .filter(|&t| {
            !slot_locked(t)
                && slots.get(t as usize).is_some()
                && menu_click::drag_slot_eligible(ck, slots, stack, t)
                && room_for_one(slots, stack, t)
        })
        .collect();
    let target = candidates
        .iter()
        .copied()
        .find(|&t| slots[t as usize].is_present())
        .or_else(|| candidates.first().copied());
    let Some(target) = target else {
        return Vec::new();
    };
    let mut ops = vec![left(slot), right(target)];
    if stack.count() > 1 {
        ops.push(left(slot));
    }
    ops
}

/// One item from the other side into `slot`.
fn pull_one(
    ck: ContainerKind,
    slots: &[ItemStack],
    slot: u16,
    other: &Range<u16>,
    last_first: bool,
) -> Vec<ClickOperation> {
    let Some(stack) = slots.get(slot as usize).filter(|s| s.is_present()) else {
        return Vec::new();
    };
    if stack.count() >= max_stack(stack) {
        return Vec::new();
    }
    let source = ordered(other, last_first).into_iter().find(|&t| {
        !slot_locked(t)
            && slots
                .get(t as usize)
                .is_some_and(|here| same_item(here, stack))
            && ck.can_take_for_pick_all(t)
    });
    let Some(source) = source else {
        return Vec::new();
    };
    let mut ops = vec![left(source), right(slot)];
    if slots[source as usize].count() > 1 {
        ops.push(left(source));
    }
    ops
}

#[cfg(test)]
mod tests {
    use eternal_game::player::menu_click::BundleClick;
    use pomme_registry::builtin::ItemKind;

    use super::*;

    const CK: ContainerKind = ContainerKind::Chest { rows: 1 };

    fn on() -> Settings {
        Settings {
            rmb_drag: true,
            lmb_drag: true,
            shift_drag: true,
            wheel: true,
            wheel_direction: WheelDirection::Normal,
            last_first: false,
            alt_drop: true,
            alt_held: false,
            blocked: false,
        }
    }

    fn chest() -> Vec<ItemStack> {
        vec![ItemStack::Empty; 9 + 36]
    }

    fn sides() -> Sides {
        Sides {
            above: 0..9,
            below: 9..45,
        }
    }

    /// Plays clicks on a copy of the menu with vanilla's rules.
    fn play(slots: &mut [ItemStack], cursor: &mut ItemStack, ops: &[ClickOperation]) {
        for op in ops {
            for (num, stack) in
                menu_click::apply_click(CK, slots, cursor, op, false, &mut BundleClick::default())
            {
                slots[num as usize] = stack;
            }
        }
    }

    fn held(held: bool) -> ContainerInput {
        ContainerInput {
            left_pressed: false,
            right_pressed: false,
            middle_pressed: false,
            mouse_pressed: false,
            mouse_released: false,
            left_held: held,
            right_held: held,
            middle_held: false,
            creative: false,
            cursor_moved: true,
            shift: false,
            hotbar_swap: None,
            swap_offhand: false,
            throw: false,
            throw_all: false,
        }
    }

    fn drag_over(
        slots: &mut [ItemStack],
        cursor: &mut ItemStack,
        path: &[u16],
        kind: QuickCraftKind,
    ) -> usize {
        let mut sent = 0;
        let first = path[0];
        let ops = start_carrying(kind, first, CK, slots, cursor).unwrap_or_default();
        sent += ops.len();
        play(slots, cursor, &ops);
        for &s in &path[1..] {
            let ops = step(&held(true), Some(s), CK, slots, cursor, false).unwrap_or_default();
            sent += ops.len();
            play(slots, cursor, &ops);
        }
        let last = *path.last().unwrap();
        let ops = step(&held(false), Some(last), CK, slots, cursor, false).unwrap_or_default();
        sent += ops.len();
        play(slots, cursor, &ops);
        sent
    }

    #[test]
    fn a_right_drag_puts_one_item_in_each_slot_once() {
        configure(on());
        let mut slots = chest();
        slots[2] = ItemStack::new(ItemKind::Stone, 5);
        let mut cursor = ItemStack::new(ItemKind::Stone, 5);
        // Slot 1 twice, and slot 2 which already holds stone.
        let sent = drag_over(
            &mut slots,
            &mut cursor,
            &[0, 1, 2, 1, 0, 3],
            QuickCraftKind::Right,
        );
        assert_eq!(sent, 4);
        assert_eq!(slots[0].count(), 1);
        assert_eq!(slots[1].count(), 1);
        assert_eq!(slots[2].count(), 6);
        assert_eq!(slots[3].count(), 1);
        assert_eq!(cursor.count(), 1);
    }

    #[test]
    fn a_right_drag_skips_slots_of_another_item() {
        configure(on());
        let mut slots = chest();
        slots[1] = ItemStack::new(ItemKind::Dirt, 3);
        let mut cursor = ItemStack::new(ItemKind::Stone, 4);
        drag_over(&mut slots, &mut cursor, &[0, 1, 2], QuickCraftKind::Right);
        assert_eq!(slots[1].count(), 3);
        assert_eq!(slots[2].count(), 1);
        assert_eq!(cursor.count(), 2);
    }

    #[test]
    fn a_left_drag_collects_matching_stacks() {
        configure(on());
        let mut slots = chest();
        slots[1] = ItemStack::new(ItemKind::Stone, 20);
        slots[2] = ItemStack::new(ItemKind::Dirt, 7);
        slots[3] = ItemStack::new(ItemKind::Stone, 30);
        let mut cursor = ItemStack::new(ItemKind::Stone, 4);
        slots[4] = ItemStack::new(ItemKind::Stone, 1);
        slots[0] = ItemStack::new(ItemKind::Stone, 5);
        let sent = drag_over(
            &mut slots,
            &mut cursor,
            &[4, 1, 2, 3, 0],
            QuickCraftKind::Left,
        );
        assert_eq!(cursor.count(), 4 + 1 + 20 + 30 + 5);
        assert_eq!(slots[2].count(), 7);
        assert!(slots[0].is_empty() && slots[1].is_empty() && slots[3].is_empty());
        assert_eq!(sent, 2 * 4);
    }

    #[test]
    fn a_left_press_and_release_is_the_vanilla_click() {
        configure(on());
        let mut slots = chest();
        slots[3] = ItemStack::new(ItemKind::Stone, 2);
        let mut cursor = ItemStack::new(ItemKind::Stone, 4);
        let sent = drag_over(&mut slots, &mut cursor, &[3], QuickCraftKind::Left);
        assert_eq!(sent, 1);
        assert_eq!(slots[3].count(), 6);
        assert!(cursor.is_empty());
    }

    #[test]
    fn a_left_press_on_another_item_is_left_to_vanilla() {
        configure(on());
        let mut slots = chest();
        slots[3] = ItemStack::new(ItemKind::Dirt, 2);
        let cursor = ItemStack::new(ItemKind::Stone, 4);
        assert!(start_carrying(QuickCraftKind::Left, 3, CK, &slots, &cursor).is_none());
        assert!(start_carrying(QuickCraftKind::Left, 4, CK, &slots, &cursor).is_none());
    }

    #[test]
    fn a_left_drag_leaves_stacks_that_would_overflow() {
        configure(on());
        let mut slots = chest();
        slots[0] = ItemStack::new(ItemKind::Stone, 60);
        slots[5] = ItemStack::new(ItemKind::Stone, 1);
        let mut cursor = ItemStack::new(ItemKind::Stone, 10);
        drag_over(&mut slots, &mut cursor, &[5, 0], QuickCraftKind::Left);
        assert_eq!(slots[0].count(), 60);
    }

    #[test]
    fn the_wheel_pushes_one_item_down_and_pulls_one_up() {
        configure(on());
        let mut slots = chest();
        slots[0] = ItemStack::new(ItemKind::Stone, 8);
        slots[11] = ItemStack::new(ItemKind::Stone, 3);
        let mut cursor = ItemStack::Empty;
        let ops = wheel(CK, &slots, &cursor, 0, -1.0, &sides());
        assert_eq!(ops.len(), 3);
        play(&mut slots, &mut cursor, &ops);
        assert!(cursor.is_empty());
        assert_eq!(slots[0].count(), 7);
        assert_eq!(slots[11].count(), 4, "joins the part stack first");
        // Up on the player's stack pulls one back from the chest.
        let ops = wheel(CK, &slots, &cursor, 11, 1.0, &sides());
        play(&mut slots, &mut cursor, &ops);
        assert!(cursor.is_empty());
        assert_eq!(slots[0].count(), 6);
        assert_eq!(slots[11].count(), 5);
    }

    #[test]
    fn the_wheel_moves_the_last_item_with_two_clicks() {
        configure(on());
        let mut slots = chest();
        slots[0] = ItemStack::new(ItemKind::Stone, 1);
        let mut cursor = ItemStack::Empty;
        let ops = wheel(CK, &slots, &cursor, 0, -1.0, &sides());
        assert_eq!(ops.len(), 2);
        play(&mut slots, &mut cursor, &ops);
        assert!(slots[0].is_empty());
        assert_eq!(slots[9].count(), 1);
        assert!(cursor.is_empty());
    }

    #[test]
    fn wheel_directions() {
        let mut slots = chest();
        slots[0] = ItemStack::new(ItemKind::Stone, 8);
        slots[20] = ItemStack::new(ItemKind::Stone, 8);
        let cursor = ItemStack::Empty;
        let count_after = |dir, slot, dy| {
            configure(Settings {
                wheel_direction: dir,
                ..on()
            });
            let mut s = slots.clone();
            let mut c = ItemStack::Empty;
            let ops = wheel(CK, &s, &cursor, slot, dy, &sides());
            play(&mut s, &mut c, &ops);
            s[slot as usize].count()
        };
        // Normal: down pushes out of the slot.
        assert_eq!(count_after(WheelDirection::Normal, 0, -1.0), 7);
        assert_eq!(count_after(WheelDirection::Normal, 0, 1.0), 9);
        // Inverted.
        assert_eq!(count_after(WheelDirection::Inverted, 0, -1.0), 9);
        assert_eq!(count_after(WheelDirection::Inverted, 0, 1.0), 7);
        // Position-aware: the chest slot's other side is below, so up pulls;
        // the inventory slot's is above, so up pushes.
        assert_eq!(count_after(WheelDirection::Positional, 0, 1.0), 9);
        assert_eq!(count_after(WheelDirection::Positional, 20, 1.0), 7);
        assert_eq!(count_after(WheelDirection::Positional, 20, -1.0), 9);
    }

    #[test]
    fn the_wheel_does_nothing_with_an_item_on_the_cursor_or_when_off() {
        configure(on());
        let mut slots = chest();
        slots[0] = ItemStack::new(ItemKind::Stone, 8);
        let held_item = ItemStack::new(ItemKind::Dirt, 1);
        assert!(wheel(CK, &slots, &held_item, 0, -1.0, &sides()).is_empty());
        configure(Settings {
            wheel: false,
            ..on()
        });
        assert!(wheel(CK, &slots, &ItemStack::Empty, 0, -1.0, &sides()).is_empty());
        configure(Settings {
            blocked: true,
            ..on()
        });
        assert!(wheel(CK, &slots, &ItemStack::Empty, 0, -1.0, &sides()).is_empty());
    }

    #[test]
    fn alt_drags_drop_each_stack() {
        configure(Settings {
            alt_held: true,
            ..on()
        });
        let mut slots = chest();
        slots[0] = ItemStack::new(ItemKind::Stone, 8);
        slots[1] = ItemStack::new(ItemKind::Dirt, 2);
        slots[3] = ItemStack::new(ItemKind::Dirt, 2);
        let mut cursor = ItemStack::Empty;
        let ops = start_empty(0, CK, &slots).expect("alt-click drops");
        assert!(matches!(
            ops[0],
            ClickOperation::Throw(ThrowClick::All { slot: 0 })
        ));
        play(&mut slots, &mut cursor, &ops);
        for s in [1, 2, 3, 1] {
            let ops = step(&held(true), Some(s), CK, &slots, &cursor, false).unwrap();
            play(&mut slots, &mut cursor, &ops);
        }
        assert!(slots[..4].iter().all(ItemStack::is_empty));
        // Without Alt it is a plain click.
        configure(on());
        assert!(start_empty(0, CK, &slots).is_none());
    }
}
