//! Eternal: the client's input (split from eternal-client-core, 2026-12-16):
//! key bindings and the actions they press, mouse, gamepad and touch
//! (`input/`), the key names text components show (`chat_component`), and
//! zoom, which is driven by a key and the scroll wheel (`zoom`).
//!
//! How to add:
//! - **A key binding**: an `Action` in `input/action.rs` and its default key in
//!   `input/bindings.rs`; the Key Binds screen lists every action.
//! - **A touch button**: `TouchButton` in `input/touch.rs`.

pub mod chat_component;
pub mod input;
pub mod zoom;
