//! Eternal: scrolling for a tooltip bigger than the screen.
//!
//! The renderer lays a tooltip out, so it is the one that knows when it
//! overflows: it reports each tooltip's overflow to [`layout`] and gets the
//! scroll offset back. The input layer asks [`take_wheel`] before it hands the
//! wheel to the container or hotbar, and gets the wheel only if the tooltip
//! on screen overflows. The overflow is the last frame's, and counts only
//! while the tooltip is still being drawn.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How far one wheel notch scrolls, in gui units (two tooltip lines).
const STEP: f32 = 20.0;

/// A tooltip that wasn't laid out for this long is gone.
const STALE: Duration = Duration::from_millis(120);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct State {
    /// What the tooltip is of, so another item starts at the top again.
    sig: u64,
    seen: Option<Instant>,
    /// How far the tooltip overflows the screen, in framebuffer pixels.
    over: (f32, f32),
    /// Scrolled so far, in gui units.
    offset: (f32, f32),
    /// Wheel notches not yet applied.
    pending: (f32, f32),
    /// Framebuffer pixels per gui unit, as last laid out.
    px: f32,
}

static STATE: Mutex<State> = Mutex::new(State {
    sig: 0,
    seen: None,
    over: (0.0, 0.0),
    offset: (0.0, 0.0),
    pending: (0.0, 0.0),
    px: 1.0,
});

impl State {
    fn live(&self, now: Instant) -> bool {
        self.seen
            .is_some_and(|seen| now.saturating_duration_since(seen) < STALE)
    }

    fn layout(&mut self, now: Instant, sig: u64, over: (f32, f32), px: f32) -> (f32, f32) {
        if sig != self.sig || !self.live(now) {
            self.offset = (0.0, 0.0);
            self.pending = (0.0, 0.0);
        }
        self.sig = sig;
        self.seen = Some(now);
        self.over = over;
        self.px = px;
        let step = |offset: f32, pending: f32, over: f32| {
            // Wheel up moves the view up.
            (offset - pending * STEP).clamp(0.0, (over / px).max(0.0))
        };
        self.offset = (
            step(self.offset.0, self.pending.0, over.0),
            step(self.offset.1, self.pending.1, over.1),
        );
        self.pending = (0.0, 0.0);
        (self.offset.0 * px, self.offset.1 * px)
    }

    fn take_wheel(&mut self, now: Instant, x: f32, y: f32, shift: bool) -> (f32, f32) {
        if !self.live(now) {
            return (x, y);
        }
        let (over_x, over_y) = (self.over.0 > 0.0, self.over.1 > 0.0);
        let (mut x, mut y) = (x, y);
        // Shift turns the wheel sideways, or the system already did.
        if over_x && x != 0.0 {
            self.pending.0 += x;
            x = 0.0;
        } else if over_x && shift && y != 0.0 {
            self.pending.0 += y;
            y = 0.0;
        } else if over_y && y != 0.0 {
            self.pending.1 += y;
            y = 0.0;
        }
        (x, y)
    }
}

/// The scroll `(x, y)` in framebuffer pixels of a tooltip `over` pixels
/// taller and wider than the screen, `px` pixels to a gui unit.
pub fn layout(sig: u64, over: (f32, f32), px: f32) -> (f32, f32) {
    let Ok(mut state) = STATE.lock() else {
        return (0.0, 0.0);
    };
    state.layout(Instant::now(), sig, over, px)
}

/// The wheel `(x, y)` left for the screen under a tooltip that scrolls.
pub fn take_wheel(x: f32, y: f32, shift: bool) -> (f32, f32) {
    let Ok(mut state) = STATE.lock() else {
        return (x, y);
    };
    state.take_wheel(Instant::now(), x, y, shift)
}

/// A hash of a tooltip's text, which tells one hovered item from another.
pub fn signature<'a>(texts: impl IntoIterator<Item = &'a str>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for text in texts {
        text.hash(&mut hasher);
        0u8.hash(&mut hasher);
    }
    hasher.finish().max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (State, Instant) {
        (State::default(), Instant::now())
    }

    #[test]
    fn the_wheel_goes_through_when_nothing_overflows() {
        let (mut s, t) = state();
        assert_eq!(s.layout(t, 1, (0.0, 0.0), 1.0), (0.0, 0.0));
        assert_eq!(s.take_wheel(t, 0.0, 1.0, false), (0.0, 1.0));
        assert_eq!(s.take_wheel(t, 1.0, 0.0, true), (1.0, 0.0));
    }

    #[test]
    fn the_wheel_scrolls_an_overflowing_tooltip_and_is_taken() {
        let (mut s, t) = state();
        s.layout(t, 1, (0.0, 100.0), 2.0);
        assert_eq!(s.take_wheel(t, 0.0, -1.0, false), (0.0, 0.0));
        // One notch is 20 gui units, 40 px at scale 2.
        assert_eq!(s.layout(t, 1, (0.0, 100.0), 2.0), (0.0, 40.0));
        // It stops at the overflow: 50 gui units.
        s.take_wheel(t, 0.0, -10.0, false);
        assert_eq!(s.layout(t, 1, (0.0, 100.0), 2.0), (0.0, 100.0));
        // And can't scroll above the top.
        s.take_wheel(t, 0.0, 10.0, false);
        assert_eq!(s.layout(t, 1, (0.0, 100.0), 2.0), (0.0, 0.0));
    }

    #[test]
    fn shift_scrolls_sideways_only_when_wide() {
        let (mut s, t) = state();
        s.layout(t, 1, (0.0, 100.0), 1.0);
        // Tall only: Shift still scrolls it up and down.
        assert_eq!(s.take_wheel(t, 0.0, -1.0, true), (0.0, 0.0));
        assert_eq!(s.layout(t, 1, (0.0, 100.0), 1.0), (0.0, 20.0));
        s.layout(t, 1, (50.0, 100.0), 1.0);
        assert_eq!(s.take_wheel(t, 0.0, -1.0, true), (0.0, 0.0));
        assert_eq!(s.layout(t, 1, (50.0, 100.0), 1.0), (20.0, 20.0));
        // A wheel the system already made sideways.
        assert_eq!(s.take_wheel(t, -1.0, 0.0, false), (0.0, 0.0));
        assert_eq!(s.layout(t, 1, (50.0, 100.0), 1.0), (40.0, 20.0));
    }

    #[test]
    fn another_item_or_a_gone_tooltip_starts_at_the_top() {
        let (mut s, t) = state();
        s.layout(t, 1, (0.0, 100.0), 1.0);
        s.take_wheel(t, 0.0, -1.0, false);
        assert_eq!(s.layout(t, 1, (0.0, 100.0), 1.0), (0.0, 20.0));
        assert_eq!(s.layout(t, 2, (0.0, 100.0), 1.0), (0.0, 0.0));
        s.take_wheel(t, 0.0, -1.0, false);
        assert_eq!(s.layout(t, 2, (0.0, 100.0), 1.0), (0.0, 20.0));
        let later = t + Duration::from_secs(1);
        assert_eq!(s.take_wheel(later, 0.0, -1.0, false), (0.0, -1.0));
        assert_eq!(s.layout(later, 2, (0.0, 100.0), 1.0), (0.0, 0.0));
    }

    #[test]
    fn signatures_tell_texts_apart() {
        assert_eq!(signature(["a", "b"]), signature(["a", "b"]));
        assert_ne!(signature(["a", "b"]), signature(["ab"]));
    }
}
