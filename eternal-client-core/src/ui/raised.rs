//! Eternal: "Hotbar Height". Lifts the hotbar and everything tied to it (the
//! status rows, the XP and jump bars, the item name, the action bar, the
//! offhand slot and the attack indicator) and the chat history by a number of
//! GUI pixels, so a taskbar or the screen's edge doesn't cover them.

use std::sync::atomic::{AtomicU8, Ordering};

/// The most the hotbar can be lifted, in GUI pixels.
pub const MAX: u8 = 40;

static LIFT: AtomicU8 = AtomicU8::new(0);

/// Sets the lift from the option.
pub fn set(gui_px: u8) {
    LIFT.store(gui_px.min(MAX), Ordering::Relaxed);
}

/// The lift in GUI pixels.
pub fn lift() -> f32 {
    f32::from(LIFT.load(Ordering::Relaxed))
}

/// `common::gui_from_bottom`, lifted.
pub fn from_bottom(screen_h: f32, n: f32, gs: f32) -> f32 {
    super::common::gui_from_bottom(screen_h, n + lift(), gs)
}

/// The slider's label.
pub fn label(gui_px: u8) -> String {
    if gui_px == 0 {
        "Hotbar Height: Default".to_owned()
    } else {
        format!("Hotbar Height: {gui_px} px")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lift_moves_bottom_anchored_things_up_by_gui_pixels() {
        set(0);
        let flat = from_bottom(720.0, 22.0, 3.0);
        set(12);
        assert_eq!(flat - from_bottom(720.0, 22.0, 3.0), 36.0);
        set(200);
        assert_eq!(lift(), f32::from(MAX));
        set(0);
    }
}
