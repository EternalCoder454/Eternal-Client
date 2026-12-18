//! Eternal: the main loop's side of the slow-frame log
//! (`eternal_core::slow_frames`, `ETERNAL_SLOW_FRAMES=<ms>`): where a frame
//! begins and ends, and what only the app can add to a slow frame's line.

use std::cell::Cell;
use std::fmt::Write as _;

use eternal_render::renderer::Renderer;

thread_local! {
    /// The pipelines built by the end of the last frame.
    static PIPELINES: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Ends the frame and logs it when slow and `in_game`: the loading screen
/// streams chunks with most of each frame on purpose. `renderer` adds the
/// GPU's own time per pass, from the last frame whose fence signalled (an
/// earlier frame: the GPU runs behind).
pub(crate) fn end(in_game: bool, renderer: Option<&Renderer>) {
    if !eternal_core::slow_frames::on() {
        return;
    }
    let created = eternal_rhi::vulkan::pipelines_created();
    let before = PIPELINES.replace(Some(created)).unwrap_or(created);
    eternal_core::slow_frames::count("pipelines_created", u64::from(created.wrapping_sub(before)));
    let Some(mut line) = eternal_core::slow_frames::end_frame().filter(|_| in_game) else {
        return;
    };
    if let Some(timings) = renderer.map(Renderer::last_timings)
        && !timings.gpu.is_empty()
    {
        line.push_str(" | gpu, an earlier frame: ");
        for (i, (name, ms)) in timings.gpu.iter().enumerate() {
            if i > 0 {
                line.push_str(", ");
            }
            let _ = write!(line, "{name} {ms:.2}");
        }
    }
    tracing::info!(target: "slow_frames", "{line}");
}
