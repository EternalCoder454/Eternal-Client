//! Eternal: Simple Voice Chat (SVC) support shared by the client and the
//! integrated server.
//!
//! Targets SVC's compatibility versions 20 and 21 (mod 2.6 and 2.7 on
//! Minecraft 26.x), and Plasmo Voice 2.x (`plasmo`). The byte layouts are
//! written from each mod's public protocol description and re-derived from
//! the packet field order; no code of either mod is used.

pub mod client;
pub mod crypto;
pub mod gate;
pub mod opus;
pub mod plasmo;
pub mod proto;
pub mod proximity;
pub mod receiver;
pub mod server;
pub mod source;

/// Voice audio is 48 kHz mono 16-bit, in 20 ms frames.
pub const SAMPLE_RATE: u32 = 48_000;
pub const FRAME_SAMPLES: usize = 960;
pub use uuid;
