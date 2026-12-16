//! The client's UI, network layer and the services around them: menus, HUD,
//! chat, the server connection and packet decoding, voice chat, zoom, plugins,
//! accounts and updates (Eternal: from pomme-client, 2026-12-15 crate split).
//! The app loop, its phases and the test harness stay in pomme-client.
//!
//! How to add:
//! - **A clientbound packet's effect**: decode it in `net/<area>_wire.rs`, turn
//!   it into a `NetworkEvent` in `net/handler.rs`, then apply that event in
//!   `pomme-client/src/app/core/network.rs` (`drain_network_events`).
//! - **A HUD element**: `ui/hud.rs` (`build_hud`), called from `hud` in
//!   `pomme-client/src/app/phases/in_game/screens.rs`.
//! - **A container screen**: a `ui/<screen>.rs` like `ui/furnace.rs`, opened
//!   and drawn from `container_screens` in the same `screens.rs`.
//! - **A menu screen**: `ui/menu/<screen>.rs`, routed from `ui/menu/mod.rs`.
//! - **An on/off setting**: one `toggle!` entry in `ui/menu/options/toggles.rs`
//!   (label, description, field, what a change needs), and one
//!   `self.toggle_row(&toggles::NAME)` where its row goes in
//!   `ui/menu/options/video_settings.rs` or `video_settings/settings_tabs.rs`.
//!   Other kinds of setting still have a row there and a branch in
//!   `apply_option_click` (`ui/menu/options.rs`).
//!
//! Test with `cargo test -p eternal-client-core --features test-harness`, then
//! the in-game scripts in `tests/ingame/ui/` that cover the screen.

/// The app's name as shown to the user.
pub const APP_NAME: &str = "Eternal Client";
/// The title screen's wordmark.
pub const WORDMARK: &str = "Eternal";

pub use eternal_client_services::account; // Eternal: in eternal-client-services (2026-12-16)
pub use eternal_client_services::display_mode; /* Eternal: in eternal-client-services
                                            * (2026-12-16) // Eternal */
pub use eternal_input::input; // Eternal: in eternal-input (2026-12-16)
#[cfg(test)]
pub mod test_util; // Eternal: bindings (2026-12-15)
pub use eternal_audio as audio;
pub use eternal_core::attribute; // Eternal: in eternal-core (2026-12-15)
pub use eternal_resources::assets; // Eternal: in eternal-resources // Eternal: its own crate (2026-12-15)
pub mod benchmark;
pub use eternal_client_services::dirs; // Eternal: in eternal-client-services (2026-12-16)
pub use eternal_client_services::discord;
pub use eternal_input::chat_component; /* Eternal: in eternal-input (2026-12-16) // Eternal: in eternal-text (2026-12-15), plus the client's key names */
// Eternal: in eternal-client-services (2026-12-16)
pub mod friends; // Eternal: friends services behind one trait
// Eternal: crash reports, offered on the next launch.
pub use eternal_client_services::crash_report; /* Eternal: in eternal-client-services
                                                 * (2026-12-16) */
// Eternal: the languages the Language screen offers.
pub use eternal_client_services::lang_names; /* Eternal: in eternal-client-services
                                               * (2026-12-16) */
pub use eternal_client_services::logging; // Eternal: in eternal-client-services (2026-12-16)
// Eternal: the Modrinth pack browser's data side (API, installs, markdown).
pub use eternal_core::mob_effect; // Eternal: in eternal-core (2026-12-15)
pub use eternal_game::entity; // Eternal: in eternal-game (2026-12-15)
pub use eternal_game::lang; // Eternal: in eternal-game (2026-12-15)
pub use eternal_modrinth as modrinth; // Eternal: its own crate (2026-12-15)
pub use eternal_net_client::net; // Eternal: in eternal-net-client (2026-12-16)
pub mod online; // Eternal
pub use eternal_game::particle; // Eternal: in eternal-game (2026-12-15)
pub use eternal_game::physics; // Eternal: in eternal-game (2026-12-15)
pub use eternal_game::player;
// Eternal: main-thread particle timing for test builds.
pub use eternal_render::particle_probe; // Eternal: in eternal-render (2026-12-15) // Eternal: in eternal-game (2026-12-15)
pub mod plugins;
// Eternal: shrinks collections left mostly empty by an unload.
// Eternal: opening a world's plugins is singleplayer-only.
#[cfg_attr(not(feature = "singleplayer"), allow(dead_code))]
pub use eternal_client_services::server_plugins; /* Eternal: in eternal-client-services
                                                  * (2026-12-16) */
pub use eternal_core::shrink;
pub use eternal_game::recipe;
pub use eternal_game::scoreboard; // Eternal: in eternal-game (2026-12-15)
pub use eternal_input::zoom; // Eternal: in eternal-input (2026-12-16)
pub use eternal_render::renderer; // Eternal: in eternal-render (2026-12-15)
pub use eternal_render::shaderpack;
pub use eternal_resources as resources;
pub use eternal_world::position; // Eternal: in eternal-world (2026-12-15) // Eternal: in eternal-render (2026-12-15) // Eternal: its own crate (2026-12-15)
pub mod local_server; // Eternal: downloaded singleplayer servers
pub mod singleplayer;
pub use eternal_game::tool; // Eternal: in eternal-game (2026-12-15)
pub use eternal_game::trade; // Eternal: in eternal-game (2026-12-15)
pub mod ui;
pub use eternal_client_services::update; // Eternal: in eternal-client-services (2026-12-16)
pub use eternal_game::user; // Eternal: in eternal-game (2026-12-15)
pub mod util;
pub use eternal_core::version; // Eternal: in eternal-core (2026-12-15)
pub use eternal_net_client::voice; // Eternal: in eternal-net-client (2026-12-16) // Eternal
pub mod world;
