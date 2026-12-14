//! Eternal Client's launcher. It installs the whole game (the client build
//! and the Minecraft assets it draws), updates it when a newer build is
//! staged, and starts it, with the accounts, servers and worlds the game
//! itself keeps.
//!
//! The game runs as its own process: GPUI and the game's winit loop each
//! want the main thread.

mod accounts;
mod assets;
mod capture;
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
    ui::run();
}
