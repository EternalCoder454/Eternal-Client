//! Eternal: how often the server answers a container click we predicted.
//! A server that agrees with the click's hashes stays quiet; a slot, cursor
//! or full-content update arriving soon after a click means a hash (or the
//! prediction) was wrong, which on a plugin menu shows as clicks that bounce
//! or need repeating. Counted here so a test can assert it stays at zero.

use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// How long after a click an update still counts as the server's answer.
const ANSWER_WINDOW_MS: u64 = 1500;

static LAST_CLICK_MS: AtomicU64 = AtomicU64::new(0);
static LAST_CLICK_MENU: AtomicI32 = AtomicI32::new(-1);
static CORRECTIONS: AtomicU32 = AtomicU32::new(0);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A click on menu `container_id` went out.
pub fn note_click(container_id: i32) {
    LAST_CLICK_MENU.store(container_id, Ordering::Relaxed);
    LAST_CLICK_MS.store(now_ms(), Ordering::Relaxed);
}

/// Whether an inbound update at `now` follows a click closely enough to be
/// its answer.
fn answers_click(last_click: u64, now: u64) -> bool {
    last_click != 0 && now.saturating_sub(last_click) <= ANSWER_WINDOW_MS
}

/// An inbound slot, cursor or content update for menu `container_id`
/// arrived; `what` names it for the log. Counted when it follows a click on
/// that menu (a new menu a click opened is not an answer).
pub fn note_inbound(container_id: i32, what: &str, differs: bool) {
    if LAST_CLICK_MENU.load(Ordering::Relaxed) == container_id
        && answers_click(LAST_CLICK_MS.load(Ordering::Relaxed), now_ms())
    {
        CORRECTIONS.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(
            "Eternal: server answered a predicted click with {what} ({})",
            if differs {
                "differs from the prediction"
            } else {
                "same as the prediction, so a hash was off"
            }
        );
    }
}

/// How many predicted clicks the server has answered so far.
#[cfg(feature = "test-harness")]
pub fn corrections() -> u32 {
    CORRECTIONS.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_update_soon_after_a_click_is_an_answer() {
        assert!(!answers_click(0, 10_000));
        assert!(answers_click(10_000, 10_000 + ANSWER_WINDOW_MS));
        assert!(!answers_click(10_000, 10_001 + ANSWER_WINDOW_MS));
    }
}
