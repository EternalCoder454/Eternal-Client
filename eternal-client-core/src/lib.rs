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

pub mod benchmark;
pub mod friends; // Eternal: friends services behind one trait
pub mod local_server; // Eternal: downloaded singleplayer servers
pub mod online; // Eternal
pub mod plugins;
pub mod singleplayer;
pub mod ui;
pub mod util;
pub mod world;
