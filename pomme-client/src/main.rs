// A release build is a window, not a console program; Windows would
// otherwise open a terminal beside it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;

fn main() {
    // Eternal: the renderer's check of one bundled Vulkan driver, run as a
    // child so a driver that crashes takes only the check down.
    // `args_os`: `args` panics on a path that isn't UTF-8 (an older Linux
    // home folder in Latin-1), and the first item is the game's own path.
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(eternal_rhi::vulkan::PROBE_ARG))
    {
        std::process::exit(eternal_rhi::vulkan::probe_driver());
    }
    // Eternal: on a hybrid CPU, the game's threads start on its performance
    // cores (`eternal_core::cores`), before any are spawned.
    eternal_core::cores::keep_on_performance_cores();
    // Eternal: the system's Vulkan driver is checked while the game loads
    // (Windows; a driver that fails there may crash the game later).
    eternal_rhi::vulkan::start_system_check();
    // Eternal: the published version, read here so a release recompiles
    // only this file (`eternal_client_services::update::set_release`).
    eternal_client_services::update::set_release(option_env!("POMME_RELEASE"));
    pomme_client::install_panic_hook();
    // Eternal: stopping while a GPU driver starts restarts the game on the
    // CPU (lavapipe).
    eternal_rhi::vulkan::cpu_fallback::install();
    pomme_client::run(
        pomme_client::LaunchArgs::parse(),
        pomme_client::Platform { data_root: None },
    );
    // Eternal: an error when the renderer couldn't start; after a restart
    // on the CPU, that copy's code once it ends.
    std::process::exit(eternal_rhi::vulkan::cpu_fallback::exit_code());
}
