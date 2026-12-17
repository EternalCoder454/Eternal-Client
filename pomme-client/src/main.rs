// A release build is a window, not a console program; Windows would
// otherwise open a terminal beside it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;

fn main() {
    // Eternal: the published version, read here so a release recompiles
    // only this file (`eternal_client_services::update::set_release`).
    eternal_client_services::update::set_release(option_env!("POMME_RELEASE"));
    pomme_client::install_panic_hook();
    pomme_client::run(
        pomme_client::LaunchArgs::parse(),
        pomme_client::Platform { data_root: None },
    );
}
