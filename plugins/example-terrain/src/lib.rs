//! Example server plugin: taller mountains.
//!
//! It hooks the terrain's final density. Inland it adds solid density below a
//! ceiling, which pushes the surface up, and more where the vanilla landscape
//! is mountainous (low erosion). Oceans keep their shape.
//!
//! Build it and install `plugin.json` plus the library into
//! `<game dir>/server_plugins/example-terrain/`.

use eternal_server_plugin_api::{
    Host, LogLevel, RouterEntry, Sampler, ServerPlugin, export_server_plugin,
};

/// How much solid density the biggest mountains gain.
const BOOST: f32 = 0.9;
/// Below this Y the boost is at full strength; it fades out by `CEILING`.
const FADE_START: f32 = 80.0;
/// Where the boost is gone.
const CEILING: f32 = 220.0;

struct Mountains;

impl ServerPlugin for Mountains {
    fn create(host: &Host) -> Self {
        host.log(
            LogLevel::Info,
            &format!("example-terrain: sea level {}", host.sea_level()),
        );
        Mountains
    }

    fn hooked_entries(&self) -> u32 {
        RouterEntry::FinalDensity.bit()
    }

    fn router(
        &self,
        _entry: RouterEntry,
        x: i32,
        y: i32,
        z: i32,
        vanilla: f32,
        sampler: &Sampler,
    ) -> f32 {
        let y = y as f32;
        if y > CEILING {
            return vanilla;
        }
        // Only the region's own landscape decides: erosion is low in
        // mountains, continentalness is high inland.
        let erosion = sampler.get(RouterEntry::Erosion, x, 0, z);
        let continents = sampler.get(RouterEntry::Continentalness, x, 0, z);
        let mountain =
            (0.35 + 0.65 * (-erosion).clamp(0.0, 1.0)) * (continents + 0.1).clamp(0.0, 1.0);
        let fade = ((CEILING - y) / (CEILING - FADE_START)).clamp(0.0, 1.0);
        vanilla + BOOST * mountain * fade
    }
}

export_server_plugin!(Mountains);
