//! Eternal: shift-drag across slots. Holding shift and a mouse button after a
//! shift-click quick-moves every other slot the cursor passes over, as if
//! each were shift-clicked (Mouse Tweaks' "shift + drag"), instead of one
//! click per slot.

use std::cell::RefCell;

use eternal_game::player::click::{ClickOperation, QuickCraftKind, QuickMoveClick};
use pomme_item::ItemStack;

use super::container::ContainerInput;

thread_local! {
    /// The sweep under way: its button and the slots it has moved. One
    /// container screen is open at a time, and its input runs on one thread.
    static SWEEP: RefCell<Option<(QuickCraftKind, Vec<u16>)>> = const { RefCell::new(None) };
}

/// A shift-click on `slot` with `kind`'s button starts a sweep.
pub fn start(kind: QuickCraftKind, slot: u16) {
    if !super::mouse_tweaks::shift_drag_enabled() {
        return;
    }
    SWEEP.with_borrow_mut(|sweep| *sweep = Some((kind, vec![slot])));
}

/// This frame's quick move, if a sweep is under way and the cursor has
/// reached a slot it hasn't moved that holds something. The sweep ends when
/// its button comes up; letting go of shift pauses it.
pub fn step(
    input: &ContainerInput,
    hovered: Option<u16>,
    slots: &[ItemStack],
) -> Option<ClickOperation> {
    SWEEP.with_borrow_mut(|sweep| {
        if !super::mouse_tweaks::shift_drag_enabled() {
            *sweep = None;
        }
        let (kind, moved) = sweep.as_mut()?;
        let held = match kind {
            QuickCraftKind::Left => input.left_held,
            _ => input.right_held,
        };
        if !held {
            *sweep = None;
            return None;
        }
        let slot = hovered?;
        if !input.shift
            || moved.contains(&slot)
            || !slots.get(slot as usize).is_some_and(ItemStack::is_present)
        {
            return None;
        }
        moved.push(slot);
        Some(ClickOperation::QuickMove(match kind {
            QuickCraftKind::Left => QuickMoveClick::Left { slot },
            _ => QuickMoveClick::Right { slot },
        }))
    })
}
