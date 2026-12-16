//! Eternal: the game's view of the controls (2026-12-15 crate split): the
//! input state answers [`PlayerControls`] through its key bindings, toggles,
//! touch and gamepad.

use eternal_game::physics::controls::{Control, PlayerControls};

use super::{Action, InputState};

impl PlayerControls for InputState {
    fn performing_action(&self, control: Control) -> bool {
        InputState::performing_action(self, control_action(control))
    }

    fn action_held(&self, control: Control) -> bool {
        InputState::action_held(self, control_action(control))
    }

    fn analog_movement_axes(&self) -> Option<glam::Vec2> {
        InputState::analog_movement_axes(self)
    }

    fn selected_slot(&self) -> u8 {
        InputState::selected_slot(self)
    }

    fn is_cursor_captured(&self) -> bool {
        InputState::is_cursor_captured(self)
    }

    fn ctrl_held(&self) -> bool {
        InputState::ctrl_held(self)
    }

    fn weak_rumble_for_instant(&self) {
        let _ = InputState::weak_rumble_for_instant(self);
    }

    fn strong_rumble_for_tick(&self) {
        let _ = InputState::strong_rumble_for_tick(self);
    }
}

/// The key binding action behind a game control.
fn control_action(control: Control) -> Action {
    match control {
        Control::Forward => Action::Forward,
        Control::Backward => Action::Backward,
        Control::StrafeLeft => Action::StrafeLeft,
        Control::StrafeRight => Action::StrafeRight,
        Control::Jump => Action::Jump,
        Control::Sneak => Action::Sneak,
        Control::Sprint => Action::Sprint,
        Control::Use => Action::Use,
        Control::Destroy => Action::Destroy,
    }
}

#[cfg(test)]
mod tests {
    use eternal_input::input::input_key::InputKey;
    use winit::keyboard::KeyCode;

    use super::*;

    /// Rebound movement keys replace the defaults in the game's view (from
    /// the movement tests, which now read a fixed set of controls).
    #[test]
    fn rebound_movement_replaces_defaults_for_the_game() {
        let mut input = InputState::released();
        input
            .key_bindings
            .set(Action::Forward, vec![InputKey::Keyboard(KeyCode::KeyI)]);
        input
            .key_bindings
            .set(Action::Backward, vec![InputKey::Keyboard(KeyCode::KeyK)]);
        input.set_key_pressed_for_test(KeyCode::KeyW, true);
        assert!(!PlayerControls::action_held(&input, Control::Forward));
        input.set_key_pressed_for_test(KeyCode::KeyI, true);
        assert!(PlayerControls::action_held(&input, Control::Forward));
        assert!(!PlayerControls::action_held(&input, Control::Backward));
        input.set_key_pressed_for_test(KeyCode::KeyK, true);
        assert!(PlayerControls::action_held(&input, Control::Backward));
    }
}

impl eternal_render::renderer::camera::LookInput for InputState {
    fn right_stick(&self) -> Option<glam::Vec2> {
        self.get_gamepad_right_analog()
    }

    fn is_cursor_captured(&self) -> bool {
        InputState::is_cursor_captured(self)
    }

    fn consume_mouse_delta(&mut self) -> (f64, f64) {
        InputState::consume_mouse_delta(self)
    }
}
