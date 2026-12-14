//! Eternal: how often the server moves the player
//! (`ClientboundPlayerPosition`). A server only does that to undo a move its
//! anticheat or physics disagreed with, or for a teleport, so a test that
//! scripts a walk through lava, water or powder snow expects the count to stay
//! where the spawn teleport left it.

use std::sync::atomic::{AtomicU32, Ordering};

static CORRECTIONS: AtomicU32 = AtomicU32::new(0);

/// The server just set the player's position.
pub fn note() {
    CORRECTIONS.fetch_add(1, Ordering::Relaxed);
}

/// How many position packets the server has sent so far.
#[cfg(feature = "test-harness")]
pub fn count() -> u32 {
    CORRECTIONS.load(Ordering::Relaxed)
}

#[cfg(feature = "test-harness")]
static MARK: AtomicU32 = AtomicU32::new(0);

/// Remembers the count now, for [`since_mark`].
#[cfg(feature = "test-harness")]
pub fn mark() {
    MARK.store(count(), Ordering::Relaxed);
}

/// Position packets since the last [`mark`].
#[cfg(feature = "test-harness")]
pub fn since_mark() -> u32 {
    count().saturating_sub(MARK.load(Ordering::Relaxed))
}
