//! Eternal: what the network thread needs to parse a chunk column itself, and
//! how many parsed columns wait for the game thread.
//!
//! The dimension's height and `min_y` are published at the exact point its
//! `DimensionInfo` event is queued, on the same thread that then reads the
//! chunk packets behind it, so a respawn followed by chunks parses with the
//! new dimension. One session runs at a time, so these are process-wide like
//! the session's wire protocol.

use std::sync::atomic::{AtomicI32, AtomicU32, AtomicUsize, Ordering};

static HEIGHT: AtomicU32 = AtomicU32::new(0);
static MIN_Y: AtomicI32 = AtomicI32::new(0);
static BACKLOG: AtomicUsize = AtomicUsize::new(0);

/// Columns queued for the game thread above which `ChunkBatchReceived` asks
/// the server to slow down; the queue itself never blocks the network thread.
pub(crate) const BACKLOG_SOFT_LIMIT: usize = 256;
/// What a backed-up client asks for per tick, in place of its own estimate.
const BACKLOG_ASK: f32 = 1.0;

pub(crate) fn set_dimension(height: u32, min_y: i32) {
    HEIGHT.store(height, Ordering::Release);
    MIN_Y.store(min_y, Ordering::Release);
}

/// The current dimension's `(height, min_y)`.
pub(crate) fn dimension() -> (u32, i32) {
    (
        HEIGHT.load(Ordering::Acquire),
        MIN_Y.load(Ordering::Acquire),
    )
}

/// A parsed column was queued.
pub(crate) fn column_queued() {
    BACKLOG.fetch_add(1, Ordering::Relaxed);
}

/// The game thread took a queued column.
pub(crate) fn column_taken() {
    let _ = BACKLOG.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
        Some(n.saturating_sub(1))
    });
}

pub(crate) fn reset_backlog() {
    BACKLOG.store(0, Ordering::Relaxed);
}

pub(crate) fn backlog() -> usize {
    BACKLOG.load(Ordering::Relaxed)
}

/// The chunks per tick to ask for given the client's own estimate: held down
/// while the game thread has a backlog, which replaces the old blocking send.
pub(crate) fn paced_ask(desired: f32, backlog: usize) -> f32 {
    if backlog > BACKLOG_SOFT_LIMIT {
        desired.min(BACKLOG_ASK)
    } else {
        desired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backlog_holds_the_ask_down() {
        assert_eq!(paced_ask(25.0, 10), 25.0);
        assert_eq!(paced_ask(25.0, BACKLOG_SOFT_LIMIT + 1), 1.0);
        assert_eq!(paced_ask(0.5, BACKLOG_SOFT_LIMIT + 1), 0.5);
    }
}
