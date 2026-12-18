use std::borrow::Cow;

use gilrs::Button;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

use super::{BindingMetadata, DisplayText};

#[macro_use]
mod catalog;
mod gamepad;
mod keyboard;
mod mouse;

pub use catalog::{GAMEPAD_INPUT_ID_PREFIX, KEYBOARD_INPUT_ID_PREFIX, MOUSE_INPUT_ID_PREFIX};

/// Represent the binding name for a physical input.
/// Bindings serialize as stable `key.keyboard.*`, `key.mouse.*`, and
/// `key.gamepad.*` strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKey {
    Keyboard(KeyCode),
    Mouse(MouseButton),
    Controller(Button),
}

/// Distinguishes an invalid input namespace from an unknown ID in a known one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputIdError {
    InvalidInputType {
        input_id: String,
    },
    UnknownBinding {
        input_type: &'static str,
        input_id: String,
    },
}

impl std::fmt::Display for InputIdError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInputType { input_id } => {
                write!(formatter, "invalid input type: {input_id}")
            }
            Self::UnknownBinding {
                input_type,
                input_id,
            } => {
                write!(formatter, "unknown {input_type} binding: {input_id}")
            }
        }
    }
}

impl std::error::Error for InputIdError {}

impl InputKey {
    /// Catalog metadata shared by persistence and display. Unsupported future
    /// keyboard codes have no catalog entry.
    pub fn metadata(&self) -> Option<BindingMetadata<'static>> {
        match self {
            Self::Keyboard(key) => keyboard::metadata_from_input(*key),
            Self::Mouse(button) => mouse::metadata_from_input(*button),
            Self::Controller(button) => gamepad::metadata_from_input(*button),
        }
    }

    /// Stable serialized input ID, drawn from the same metadata as display
    /// text.
    pub fn input_id(&self) -> Option<Cow<'static, str>> {
        match self {
            Self::Keyboard(key) => keyboard::input_id_from_input(*key),
            Self::Mouse(button) => mouse::input_id_from_input(*button),
            Self::Controller(button) => gamepad::input_id_from_input(*button),
        }
    }

    /// Decode a stable input ID, distinguishing unsupported namespaces from
    /// unknown bindings within a supported namespace.
    pub fn from_input_id(input_id: &str) -> Result<Self, InputIdError> {
        let unknown_binding = |input_type| InputIdError::UnknownBinding {
            input_type,
            input_id: input_id.to_owned(),
        };
        if input_id.starts_with(MOUSE_INPUT_ID_PREFIX) {
            return mouse::input_from_input_id(input_id).ok_or_else(|| unknown_binding("mouse"));
        }
        if input_id.starts_with(GAMEPAD_INPUT_ID_PREFIX) {
            return gamepad::input_from_input_id(input_id)
                .ok_or_else(|| unknown_binding("gamepad"));
        }
        if input_id.starts_with(KEYBOARD_INPUT_ID_PREFIX) {
            return keyboard::input_from_input_id(input_id)
                .ok_or_else(|| unknown_binding("keyboard"));
        }
        Err(InputIdError::InvalidInputType {
            input_id: input_id.to_owned(),
        })
    }

    /// Display metadata independent of the serialized binding ID.
    /// Keyboard names do not reflect the active OS keyboard layout.
    pub fn display_text(&self) -> DisplayText<'static> {
        self.metadata()
            .map_or(super::NOT_BOUND, |metadata| metadata.display)
    }

    /// Translated physical-input label, or its English fallback.
    /// Vanilla `InputConstants.Key.getDisplayName`: a printable key shows the
    /// layout's character (Z where AZERTY prints it, not W), once a key
    /// event has told us what it is ([`note_layout_key`]).
    pub fn display_name(&self) -> Cow<'static, str> {
        if let InputKey::Keyboard(code) = self
            && let Some(name) = layout_name(*code)
        {
            return Cow::Owned(name);
        }
        self.display_text().resolve()
    }
}

static LAYOUT_NAMES: std::sync::LazyLock<
    std::sync::RwLock<std::collections::HashMap<KeyCode, String>>,
> = std::sync::LazyLock::new(Default::default);

/// Eternal: what the active layout prints for a printable key, learned from
/// key events (`text`: the key's text without modifiers). Vanilla asks GLFW
/// (`glfwGetKeyName`); winit has no such query.
pub fn note_layout_key(code: KeyCode, text: &str) {
    if !layout_printable(code) {
        return;
    }
    let mut chars = text.chars();
    let (Some(ch), None) = (chars.next(), chars.next()) else {
        return;
    };
    if ch.is_control() || ch.is_whitespace() {
        return;
    }
    let name: String = ch.to_uppercase().collect();
    let Ok(mut names) = LAYOUT_NAMES.write() else {
        return;
    };
    if names.get(&code) != Some(&name) {
        names.insert(code, name);
    }
}

fn layout_name(code: KeyCode) -> Option<String> {
    LAYOUT_NAMES.read().ok()?.get(&code).cloned()
}

/// The keys GLFW names by layout: letters, digits and punctuation.
fn layout_printable(code: KeyCode) -> bool {
    use KeyCode::*;
    matches!(
        code,
        KeyA | KeyB
            | KeyC
            | KeyD
            | KeyE
            | KeyF
            | KeyG
            | KeyH
            | KeyI
            | KeyJ
            | KeyK
            | KeyL
            | KeyM
            | KeyN
            | KeyO
            | KeyP
            | KeyQ
            | KeyR
            | KeyS
            | KeyT
            | KeyU
            | KeyV
            | KeyW
            | KeyX
            | KeyY
            | KeyZ
            | Digit0
            | Digit1
            | Digit2
            | Digit3
            | Digit4
            | Digit5
            | Digit6
            | Digit7
            | Digit8
            | Digit9
            | Minus
            | Equal
            | BracketLeft
            | BracketRight
            | Backslash
            | Semicolon
            | Quote
            | Backquote
            | Comma
            | Period
            | Slash
            | IntlBackslash
    )
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn a_printable_key_shows_the_layouts_character() {
        note_layout_key(KeyCode::KeyW, "z");
        assert_eq!(InputKey::Keyboard(KeyCode::KeyW).display_name(), "Z");
        note_layout_key(KeyCode::F5, "x");
        assert_ne!(InputKey::Keyboard(KeyCode::F5).display_name(), "X");
        note_layout_key(KeyCode::KeyQ, "\u{7f}");
        assert_ne!(InputKey::Keyboard(KeyCode::KeyQ).display_name(), "\u{7f}");
    }
}
