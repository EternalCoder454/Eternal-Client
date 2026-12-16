//! The chunk-load benchmark's start and end, and render distance changes.

#[allow(unused_imports)]
use super::*;

/// Starts the chunk-load benchmark at `rd`, from the pause menu or
/// `--chunk-bench`.
pub fn start_chunk_load(
    core: &mut AppCore,
    gfx: &Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    rd: u32,
) {
    game.chunk_load_bench = Some(ChunkLoadBench::new(
        rd,
        game.server_render_distance,
        core.menu.chunk_detail,
        BenchMode::Windowed {
            gpu: gfx.renderer.gpu_name().to_owned(),
            vulkan: gfx.renderer.api_version().to_owned(),
            resolution: (gfx.renderer.screen_width(), gfx.renderer.screen_height()),
        },
        *game.player.position,
    ));
    game.chunk_load_result = None;
    // Drop to the minimum render distance so the server unloads the far
    // chunks; the driver raises it to the target once the reset settles.
    apply_render_distance(
        core,
        game,
        connection,
        eternal_client_core::benchmark::CHUNK_LOAD_MIN_RD,
    );
}

/// Set the chunk-load benchmark's render distance and push it to the server
/// as it ramps the distance up and down.
pub(super) fn apply_render_distance(
    core: &mut AppCore,
    game: &mut GameState,
    connection: &ConnectionHandle,
    rd: u32,
) {
    core.menu.set_bench_render_distance(rd);
    game.sync_client_information(
        connection,
        rd,
        core.menu.chat_options,
        core.menu.skin_options(),
    );
}

/// Puts back the render distance the chunk-load benchmark replaced, on the
/// server too.
pub(super) fn end_chunk_load(
    core: &mut AppCore,
    game: &mut GameState,
    connection: &ConnectionHandle,
) {
    if let Some(rd) = core.menu.restore_bench_render_distance() {
        game.sync_client_information(
            connection,
            rd,
            core.menu.chat_options,
            core.menu.skin_options(),
        );
    }
}
