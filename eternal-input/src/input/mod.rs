//! Key and button bindings: actions, inputs, the binding table, control
//! options and the touch layout (Eternal: from `app/input`, 2026-12-15 crate
//! split; the live `InputState` stays in the app).

pub mod action;
pub mod controls;
pub mod input_key;
pub mod key_bindings;
pub mod metadata;
pub mod touch;

pub use action::Action;
pub use controls::ControlOptions;
pub use input_key::InputKey;
pub use key_bindings::KeyBindings;
pub use metadata::{ActionId, BindingMetadata, DisplayText, NOT_BOUND, StringId};

/// What plugins and zoom read of the live input (the app's `InputState`).
pub trait InputQuery {
    fn action_held(&self, action: Action) -> bool;
    fn action_input_just_pressed(&self, action: Action) -> bool;
    fn input_pressed(&self, input: &InputKey) -> bool;
    fn input_just_pressed(&self, input: &InputKey) -> bool;
    fn key_bindings(&self) -> &KeyBindings;
}
