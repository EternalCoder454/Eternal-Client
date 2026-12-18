//! Eternal: where the game feeds opt-in telemetry
//! (`eternal_client_services::telemetry`): the machine once the renderer
//! is up, frames while in a world, and a session's numbers when it ends.
//! Every call is a no-op unless the player turned that part on.

use eternal_client_services::telemetry::{self, Hardware, Performance};

use super::core::AppCore;
use crate::renderer::Renderer;

/// At start, before anything is sent: where the id lives, the names reports
/// must not carry, and any crash report not sent yet.
pub fn start(core: &AppCore) {
    telemetry::set_game_dir(core.data_dirs.game_dir.clone());
    #[cfg(feature = "test-harness")]
    telemetry::no_default_url();
    telemetry::set_private_words(vec![core.user.username.clone()]);
    telemetry::upload_crashes();
}

/// Once the renderer is up: the machine.
pub fn hardware(renderer: &Renderer, display: [u32; 2], refresh_hz: u32) {
    if !telemetry::options().hardware {
        return;
    }
    let (cpu, ram_mb, _) = eternal_client_core::ui::eternal_debug::telemetry_system();
    telemetry::report_hardware(&Hardware {
        os_version: os_version(),
        cpu,
        cpu_threads: std::thread::available_parallelism().map_or(0, |n| n.get() as u32),
        ram_mb,
        gpu: renderer.gpu_name().to_owned(),
        gpu_vendor: renderer.gpu_vendor().to_owned(),
        gpu_driver: renderer.api_version().to_owned(),
        vram_mb: renderer
            .vram()
            .map_or(0, |(_, _, card)| card / (1024 * 1024)),
        display,
        refresh_hz,
    });
}

/// A world's session ended (or the game is closing in one): its frames
/// and settings.
pub fn session_ended(core: &AppCore, resolution: [u32; 2], singleplayer: bool) {
    let (frames, avg_fps, low1_fps) = telemetry::take_frames();
    if frames == 0 || !telemetry::options().performance {
        return;
    }
    let (_, _, game_mb) = eternal_client_core::ui::eternal_debug::telemetry_system();
    let menu = &core.menu;
    telemetry::report_performance(&Performance {
        minutes: frames as f32 / avg_fps.max(1.0) / 60.0,
        frames,
        avg_fps,
        low1_fps,
        peak_ram_mb: game_mb,
        resolution,
        render_distance: menu.render_distance,
        shader_pack: menu.shader_pack.is_some(),
        distant_terrain: menu.distant_terrain > 0,
        mode: if singleplayer {
            "singleplayer"
        } else {
            "multiplayer"
        }
        .to_owned(),
    });
}

/// The OS release, as plain as it comes.
fn os_version() -> String {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                    .map(|v| v.trim_matches('"').to_owned())
            })
            .unwrap_or_else(|| "Linux".into())
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::consts::OS.to_owned()
    }
}
