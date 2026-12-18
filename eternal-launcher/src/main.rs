//! Eternal Client's launcher. It installs the whole game (the client build
//! and the Minecraft assets it draws), updates it when a newer build is
//! staged, and starts it, with the accounts, servers and worlds the game
//! itself keeps.
//!
//! The game runs as its own process: GPUI and the game's winit loop each
//! want the main thread.

// Eternal: no console window beside the launcher's own in a release build;
// what used to go to it goes to `launcher.log` (`fatal.rs`).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod accounts;
mod assets;
mod capture;
mod fatal;
mod game;
mod log_line;
mod log_rows;
mod log_search;
#[cfg(test)]
mod log_shot;
mod log_style;
mod log_view;
mod mc_codes;
mod settings;
mod theme;
mod ui;

fn main() {
    fatal::start_log();
    fatal::install_hook();
    // Eternal: GPUI panics when it can't set up graphics at all; the game
    // can still be installed and started without the launcher's window.
    if std::panic::catch_unwind(ui::run).is_err() {
        fatal::without_window(&fatal::last_panic());
    }
}
