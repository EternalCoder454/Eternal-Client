//! Eternal: main-thread time spent on particles, summed per phase and
//! logged every few seconds (`particle probe` lines in the client log), so
//! Async Particles can be timed ON against OFF. Test builds only.

use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

/// Tick, extract, prepare (microseconds), frames, ticks, live particles.
static SUMS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

#[derive(Clone, Copy)]
pub(crate) enum Phase {
    Tick = 0,
    Extract = 1,
    Prepare = 2,
}

pub(crate) fn time<T>(phase: Phase, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    SUMS[phase as usize].fetch_add(start.elapsed().as_micros() as u64, Relaxed);
    if matches!(phase, Phase::Tick) {
        SUMS[4].fetch_add(1, Relaxed);
    }
    out
}

/// Called once a frame with the live particle count.
pub(crate) fn frame(live: usize) {
    SUMS[3].fetch_add(1, Relaxed);
    SUMS[5].fetch_add(live as u64, Relaxed);
    if SUMS[3].load(Relaxed) < 240 {
        return;
    }
    let take = |i: usize| SUMS[i].swap(0, Relaxed) as f64;
    let (tick, extract, prepare, frames, ticks, live) =
        (take(0), take(1), take(2), take(3), take(4), take(5));
    if live / frames < 100.0 {
        return;
    }
    tracing::debug!(
        "particle probe: tick {:.3} ms/tick, extract {:.3} ms/frame, prepare {:.3} ms/frame, live {:.0}",
        tick / ticks.max(1.0) / 1000.0,
        extract / frames / 1000.0,
        prepare / frames / 1000.0,
        live / frames
    );
}
