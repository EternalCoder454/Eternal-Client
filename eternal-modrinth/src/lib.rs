//! Eternal: an in-game browser for Modrinth's resource packs and shader packs.
//! This is the data side (the API, installs, local hashes, markdown); the
//! screens are in `eternal-client-core`'s `ui/menu/modrinth/`. Written against
//! Modrinth's public API v2 docs (docs.modrinth.com). GPL-3.0-or-later.

pub mod api;
pub mod client;
#[cfg(any(test, feature = "test-harness", feature = "test-util"))]
pub mod fixture;
pub mod hashes;
pub mod install;
pub mod markdown;

/// The game version the browser filters to until its toggle shows them all.
pub const DEFAULT_GAME_VERSION: &str = "26.4";
