//! Eternal: a log line every 30 s while the sky resolves to black, naming the
//! biomes around the camera and whether each sets a sky colour, to find why
//! a server's sky renders black. Costs nothing while the sky has colour.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::app::phases::in_game::GameState;

static TICKS: AtomicU32 = AtomicU32::new(0);

pub(crate) fn log(game: &GameState) {
    if TICKS.fetch_add(1, Ordering::Relaxed) % 600 != 0 {
        return;
    }
    let sky = game.environment_probe.current().sky_color;
    if sky.max_element() > 0.02 {
        return;
    }
    let layers = &game.environment.sky_color;
    let around: Vec<String> = game
        .biome_weights
        .0
        .iter()
        .take(4)
        .map(|(id, weight)| {
            let sets = layers.biomes.get(*id as usize).map_or("out of range", |m| {
                if m.is_some() { "sets sky" } else { "no sky" }
            });
            format!("#{id} ({weight:.2}, {sets})")
        })
        .collect();
    tracing::warn!(
        "Sky is black: sky={sky:?}, dimension layer={}, biome layers={}, timeline tracks={}, plains=#{}, around: {}",
        layers.dimension.is_some(),
        layers.biomes.len(),
        layers.tracks.len(),
        game.environment.plains,
        around.join(", "),
    );
}
