// Eternal: an in-game browser for Modrinth's resource packs and shader packs.
// This is the data side (the API, installs, local hashes, markdown); the
// screens are in `ui/menu/modrinth/`. Written against Modrinth's public API v2
// docs (docs.modrinth.com). GPL-3.0-or-later.

pub(crate) mod api;
pub(crate) mod client;
#[cfg(any(test, feature = "test-harness"))]
pub(crate) mod fixture;
pub(crate) mod hashes;
pub(crate) mod install;
pub(crate) mod markdown;

/// The game version the browser filters to until its toggle shows them all.
pub(crate) const DEFAULT_GAME_VERSION: &str = "26.4";
