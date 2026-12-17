//! Eternal: the client's services that know nothing of the game screen
//! (split from eternal-client-core, 2026-12-16): accounts, self-update, data
//! folders, Discord presence, logging and crash reports, display modes,
//! language names, server plugins and the background file writer.
//!
//! How to add a service: a module here when it needs no UI, network or
//! input state; otherwise it belongs in eternal-client-core.

pub mod account;
pub mod crash_report;
pub mod dirs;
pub mod discord;
pub mod disk_writer;
pub mod display_mode;
pub mod lang_names;
pub mod logging;
pub mod server_plugins;
pub mod telemetry;
pub mod update;
