//! Eternal: the client's protocol-side code that needs no client state
//! (2026-12-15 crate split): older servers' wire translated to and from
//! 26.4, and the server's command tree.
//!
//! How to add:
//! - **Support for an older protocol version**: a translation module in
//!   `translate/` (see `translate/mod.rs` for how versions lift to 26.4).
//! - **Command tree handling**: `commands.rs`.
//!
//! Test with `cargo test -p eternal-net`, then
//! `tests/ingame/world/join` against the version's server.

pub mod commands;
pub mod translate;

pub const MAX_SLOT_DISPLAY_DEPTH: usize = 64;
