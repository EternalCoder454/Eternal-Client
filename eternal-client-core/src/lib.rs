//! The client's UI, network layer and the services around them: menus, HUD,
//! chat, the server connection and packet decoding, voice chat, zoom, plugins,
//! accounts and updates (Eternal: from pomme-client, 2026-12-15 crate split).
//! The app loop, its phases and the test harness stay in pomme-client.

/// The app's name as shown to the user.
pub const APP_NAME: &str = "Eternal Client";
/// The title screen's wordmark.
pub const WORDMARK: &str = "Eternal";

pub mod account;
pub mod display_mode; // Eternal
pub mod input;
#[cfg(test)]
pub mod test_util; // Eternal: bindings (2026-12-15)
pub use eternal_audio as audio;
pub use eternal_core::attribute; // Eternal: in eternal-core (2026-12-15)
pub use eternal_resources::assets; // Eternal: in eternal-resources // Eternal: its own crate (2026-12-15)
pub mod benchmark;
pub mod chat_component; // Eternal: in eternal-text (2026-12-15), plus the client's key names
pub mod dirs;
pub mod discord;
pub mod friends; // Eternal: friends services behind one trait
pub use eternal_game::entity; // Eternal: in eternal-game (2026-12-15)
pub use eternal_game::lang; // Eternal: in eternal-game (2026-12-15)
// Eternal: the languages the Language screen offers.
pub mod lang_names;
// Eternal: crash reports, offered on the next launch.
pub mod crash_report;
pub mod logging;
// Eternal: the Modrinth pack browser's data side (API, installs, markdown).
pub use eternal_core::mob_effect; // Eternal: in eternal-core (2026-12-15)
pub use eternal_modrinth as modrinth; // Eternal: its own crate (2026-12-15)
pub mod net;
pub mod online; // Eternal
pub use eternal_game::particle; // Eternal: in eternal-game (2026-12-15)
pub use eternal_game::physics; // Eternal: in eternal-game (2026-12-15)
pub use eternal_game::player;
// Eternal: main-thread particle timing for test builds.
pub use eternal_render::particle_probe; // Eternal: in eternal-render (2026-12-15) // Eternal: in eternal-game (2026-12-15)
pub mod plugins;
pub use eternal_game::recipe;
pub use eternal_game::scoreboard; // Eternal: in eternal-game (2026-12-15)
pub use eternal_render::renderer; // Eternal: in eternal-render (2026-12-15)
pub use eternal_resources as resources;
pub use eternal_world::position; // Eternal: in eternal-world (2026-12-15)
pub mod zoom;
// Eternal: shrinks collections left mostly empty by an unload.
// Eternal: opening a world's plugins is singleplayer-only.
#[cfg_attr(not(feature = "singleplayer"), allow(dead_code))]
pub mod server_plugins;
pub use eternal_core::shrink;
pub use eternal_render::shaderpack; // Eternal: in eternal-render (2026-12-15) // Eternal: its own crate (2026-12-15)
pub mod local_server; // Eternal: downloaded singleplayer servers
pub mod singleplayer;
pub use eternal_game::tool; // Eternal: in eternal-game (2026-12-15)
pub use eternal_game::trade; // Eternal: in eternal-game (2026-12-15)
pub mod ui;
pub mod update;
pub use eternal_game::user; // Eternal: in eternal-game (2026-12-15)
pub mod util;
pub use eternal_core::version; // Eternal: in eternal-core (2026-12-15)
pub mod voice; // Eternal
pub mod world;
