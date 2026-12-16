//! Eternal: the client's protocol-side code that needs no client state
//! (2026-12-15 crate split): older servers' wire translated to and from
//! 26.4, and the server's command tree.

pub mod commands;
pub mod translate;

pub const MAX_SLOT_DISPLAY_DEPTH: usize = 64;
