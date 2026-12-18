//! Eternal: a log of the slow frames, to find what a rare frame-time spike
//! is made of. The harness's `frame_times` step and its 1% low say spikes
//! happen; averaged, they can't say which phase a single 10 ms frame spent
//! its time in.
//!
//! `ETERNAL_SLOW_FRAMES=<ms>` turns it on: every frame whose CPU time (from
//! the start of the redraw to the end of the main loop's work, the frame
//! pacing's sleep left out) passes `<ms>` gets one log line with
//! - the main loop's phases ([`lap`]), which add up to the frame;
//! - the renderer's frame's steps ([`lap_render`]), part of the same sum;
//! - parts measured inside a phase ([`add`]), not in the sum;
//! - the counts of the work that explains them ([`count`]).
//!
//! Off, each checkpoint is one relaxed load of a bool and a branch. On, the
//! frame's numbers go in fixed arrays in a thread local, so nothing
//! allocates until a slow frame is written out. Checkpoints on any thread
//! but the one running the frame are ignored.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Set once by [`init`]; every checkpoint branches on it.
static ON: AtomicBool = AtomicBool::new(false);
static THRESHOLD_NS: AtomicU64 = AtomicU64::new(0);

/// Room for the frame's timings and counts; more distinct names than this
/// are dropped, which a slow line would show as a missing phase.
const TIMINGS: usize = 80;
const COUNTS: usize = 32;

/// Reads `ETERNAL_SLOW_FRAMES` (milliseconds) once, at start. Returns the
/// threshold when the log is on.
pub fn init() -> Option<Duration> {
    let ms: f64 = std::env::var("ETERNAL_SLOW_FRAMES")
        .ok()?
        .trim()
        .parse()
        .ok()?;
    if !ms.is_finite() || ms < 0.0 {
        return None;
    }
    let threshold = Duration::from_secs_f64(ms / 1000.0);
    turn_on(threshold);
    Some(threshold)
}

fn turn_on(threshold: Duration) {
    THRESHOLD_NS.store(
        u64::try_from(threshold.as_nanos()).unwrap_or(u64::MAX),
        Ordering::Relaxed,
    );
    ON.store(true, Ordering::Relaxed);
}

/// Whether the log is on: for work done only to feed it.
#[inline(always)]
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A main-loop phase: the time since the last checkpoint.
    Phase,
    /// A step of the renderer's frame: likewise, listed on its own.
    Render,
    /// Measured inside a phase, so not in the frame's sum.
    Part,
}

struct Frame {
    start: Option<Instant>,
    /// The last checkpoint; `None` outside a frame, where checkpoints are
    /// dropped.
    last: Option<Instant>,
    /// When the last frame ended, for the time between frames (pacing, the
    /// limiter, the event loop).
    ended: Option<Instant>,
    gap: Option<Duration>,
    timings: [(&'static str, Kind, Duration); TIMINGS],
    timing_len: usize,
    counts: [(&'static str, u64); COUNTS],
    count_len: usize,
}

impl Frame {
    const fn new() -> Self {
        Self {
            start: None,
            last: None,
            ended: None,
            gap: None,
            timings: [("", Kind::Phase, Duration::ZERO); TIMINGS],
            timing_len: 0,
            counts: [("", 0); COUNTS],
            count_len: 0,
        }
    }

    /// Adds to `name`'s entry, so a phase run twice a frame sums.
    fn time(&mut self, name: &'static str, kind: Kind, took: Duration) {
        let used = &mut self.timings[..self.timing_len];
        if let Some(entry) = used.iter_mut().find(|e| e.1 == kind && e.0 == name) {
            entry.2 += took;
        } else if self.timing_len < TIMINGS {
            self.timings[self.timing_len] = (name, kind, took);
            self.timing_len += 1;
        }
    }

    fn count(&mut self, name: &'static str, n: u64) {
        let used = &mut self.counts[..self.count_len];
        if let Some(entry) = used.iter_mut().find(|e| e.0 == name) {
            entry.1 += n;
        } else if self.count_len < COUNTS {
            self.counts[self.count_len] = (name, n);
            self.count_len += 1;
        }
    }

    /// The slow frame's line: its total, then each group in the order the
    /// frame met it. Entries under 0.01 ms are left out.
    fn line(&self, total: Duration) -> String {
        let mut line = format!("slow frame {:.2} ms", ms(total));
        if let Some(gap) = self.gap {
            let _ = write!(line, " (between frames {:.2} ms)", ms(gap));
        }
        for (kind, label) in [
            (Kind::Phase, ": "),
            (Kind::Render, " | render: "),
            (Kind::Part, " | parts: "),
        ] {
            let mut first = true;
            for &(name, _, took) in self.timings[..self.timing_len]
                .iter()
                .filter(|e| e.1 == kind && e.2 >= Duration::from_micros(10))
            {
                line.push_str(if first { label } else { ", " });
                first = false;
                let _ = write!(line, "{name} {:.2}", ms(took));
            }
        }
        if self.count_len > 0 {
            line.push_str(" | counts: ");
            for (i, &(name, n)) in self.counts[..self.count_len].iter().enumerate() {
                if i > 0 {
                    line.push_str(", ");
                }
                let _ = write!(line, "{name} {n}");
            }
        }
        line
    }
}

thread_local! {
    static FRAME: RefCell<Frame> = const { RefCell::new(Frame::new()) };
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Starts a frame: the main loop's redraw, before any work.
pub fn begin_frame() {
    if !on() {
        return;
    }
    let now = Instant::now();
    FRAME.with_borrow_mut(|f| {
        f.gap = f.ended.map(|ended| now - ended);
        f.start = Some(now);
        f.last = Some(now);
        f.timing_len = 0;
        f.count_len = 0;
    });
}

/// Ends the frame; the time since the last checkpoint is `rest`. For a frame
/// slower than the threshold, returns its line.
pub fn end_frame() -> Option<String> {
    if !on() {
        return None;
    }
    let now = Instant::now();
    FRAME.with_borrow_mut(|f| {
        let start = f.start.take()?;
        let last = f.last.take()?;
        f.ended = Some(now);
        f.time("rest", Kind::Phase, now - last);
        let total = now - start;
        (u64::try_from(total.as_nanos()).unwrap_or(u64::MAX) > THRESHOLD_NS.load(Ordering::Relaxed))
            .then(|| f.line(total))
    })
}

/// Closes a main-loop phase: the time since the last checkpoint goes to
/// `name`, the work just done.
#[inline]
pub fn lap(name: &'static str) {
    if on() {
        checkpoint(name, Kind::Phase);
    }
}

/// [`lap`] for a step of the renderer's frame.
#[inline]
pub fn lap_render(name: &'static str) {
    if on() {
        checkpoint(name, Kind::Render);
    }
}

#[inline(never)]
fn checkpoint(name: &'static str, kind: Kind) {
    let now = Instant::now();
    FRAME.with_borrow_mut(|f| {
        if let Some(last) = f.last.replace(now) {
            f.time(name, kind, now - last);
        } else {
            f.last = None;
        }
    });
}

/// The start of a part, `None` when the log is off.
#[inline]
pub fn start() -> Option<Instant> {
    if on() { Some(Instant::now()) } else { None }
}

/// Adds the time since `started` (from [`start`]) to the part `name`.
#[inline]
pub fn add_since(name: &'static str, started: Option<Instant>) {
    if let Some(started) = started {
        add(name, started.elapsed());
    }
}

/// Adds `took` to the part `name`, measured inside a phase.
#[inline]
pub fn add(name: &'static str, took: Duration) {
    if on() {
        record_part(name, took);
    }
}

#[inline(never)]
fn record_part(name: &'static str, took: Duration) {
    FRAME.with_borrow_mut(|f| {
        if f.last.is_some() {
            f.time(name, Kind::Part, took);
        }
    });
}

/// Adds `n` to the frame's count `name`.
#[inline]
pub fn count(name: &'static str, n: u64) {
    if on() && n > 0 {
        record_count(name, n);
    }
}

#[inline(never)]
fn record_count(name: &'static str, n: u64) {
    FRAME.with_borrow_mut(|f| {
        if f.last.is_some() {
            f.count(name, n);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_frame_lists_its_phases_parts_and_counts() {
        turn_on(Duration::ZERO);
        // Outside a frame nothing is kept.
        lap("before");
        count("before", 1);
        begin_frame();
        std::thread::sleep(Duration::from_millis(2));
        lap("net");
        add("net/chunks", Duration::from_millis(1));
        lap_render("frames.wait");
        lap("net");
        count("chunks", 2);
        count("chunks", 3);
        count("none", 0);
        let line = end_frame().expect("over a zero threshold");
        assert!(line.starts_with("slow frame "), "{line}");
        assert!(line.contains(": net "), "{line}");
        assert!(line.contains("| parts: net/chunks 1.00"), "{line}");
        assert!(line.contains("| counts: chunks 5"), "{line}");
        assert!(!line.contains("before"), "{line}");
        assert!(!line.contains("none"), "{line}");
        // The next frame knows the gap since this one.
        begin_frame();
        std::thread::sleep(Duration::from_millis(1));
        let line = end_frame().unwrap();
        assert!(line.contains("between frames"), "{line}");
    }
}
