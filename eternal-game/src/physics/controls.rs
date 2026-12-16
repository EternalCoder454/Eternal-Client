//! What movement and interaction read of the player's controls (Eternal,
//! 2026-12-15 crate split): the client's input state implements
//! [`PlayerControls`] over its key bindings, toggles, touch and gamepad;
//! [`HeldControls`] is a fixed set, for a neutral input and for tests.

use std::collections::HashSet;

/// A control the game asks about (the client's key binding actions of the
/// same names).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    Forward,
    Backward,
    StrafeLeft,
    StrafeRight,
    Jump,
    Sneak,
    Sprint,
    Use,
    Destroy,
}

/// The player's controls as the game reads them.
pub trait PlayerControls {
    /// Vanilla `KeyMapping.isDown`, toggles applied.
    fn performing_action(&self, control: Control) -> bool;
    /// The control's key held (Auto Walk holds Forward).
    fn action_held(&self, control: Control) -> bool;
    /// The movement stick, in vanilla movement axes
    /// ([`gamepad_movement_axes`]).
    fn analog_movement_axes(&self) -> Option<glam::Vec2>;
    /// The selected hotbar slot.
    fn selected_slot(&self) -> u8;
    fn is_cursor_captured(&self) -> bool;
    fn ctrl_held(&self) -> bool;
    /// A short controller rumble (vanilla's "instant").
    fn weak_rumble_for_instant(&self);
    /// A strong controller rumble for one tick.
    fn strong_rumble_for_tick(&self);
}

/// Left-stick deflection past which a direction counts as a digital press.
pub const STICK_MOVEMENT_THRESHOLD: f32 = 0.25;

/// Converts gilrs left-stick axes into vanilla movement axes: X is `xxa`
/// (positive left, negative right) and Y is `zza` (positive forward).
pub fn gamepad_movement_axes(analog: glam::Vec2) -> glam::Vec2 {
    glam::vec2(-analog.x, analog.y)
}

/// A fixed set of held controls: none for a neutral input.
#[derive(Clone, Debug, Default)]
pub struct HeldControls {
    held: HashSet<Control>,
    pub analog: Option<glam::Vec2>,
    pub slot: u8,
    pub cursor_captured: bool,
}

impl HeldControls {
    pub fn press(&mut self, control: Control) {
        self.held.insert(control);
    }

    pub fn release(&mut self, control: Control) {
        self.held.remove(&control);
    }
}

impl PlayerControls for HeldControls {
    fn performing_action(&self, control: Control) -> bool {
        self.held.contains(&control)
    }

    fn action_held(&self, control: Control) -> bool {
        self.held.contains(&control)
    }

    fn analog_movement_axes(&self) -> Option<glam::Vec2> {
        self.analog
    }

    fn selected_slot(&self) -> u8 {
        self.slot
    }

    fn is_cursor_captured(&self) -> bool {
        self.cursor_captured
    }

    fn ctrl_held(&self) -> bool {
        false
    }

    fn weak_rumble_for_instant(&self) {}

    fn strong_rumble_for_tick(&self) {}
}
