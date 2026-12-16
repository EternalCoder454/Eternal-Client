//! Eternal: Video Settings > Performance's More Culling toggles, read where
//! each cull happens (beacon beams, sign text, item frames and paintings,
//! rain and snow).

use std::sync::atomic::{AtomicBool, Ordering};

static BEAM: AtomicBool = AtomicBool::new(true);
static SIGN_TEXT: AtomicBool = AtomicBool::new(true);
static FRAMES: AtomicBool = AtomicBool::new(true);
static WEATHER: AtomicBool = AtomicBool::new(true);

/// Beam segments outside the view or behind terrain are not built.
pub fn beam() -> bool {
    BEAM.load(Ordering::Relaxed)
}

/// Sign text facing away from the camera is not drawn.
pub fn sign_text() -> bool {
    SIGN_TEXT.load(Ordering::Relaxed)
}

/// Item frame and painting faces and contents that cannot be seen are
/// not drawn.
pub fn frames() -> bool {
    FRAMES.load(Ordering::Relaxed)
}

/// Rain and snow columns hidden by terrain are not drawn.
pub fn weather() -> bool {
    WEATHER.load(Ordering::Relaxed)
}

pub fn set(beam: bool, sign_text: bool, frames: bool, weather: bool) {
    BEAM.store(beam, Ordering::Relaxed);
    SIGN_TEXT.store(sign_text, Ordering::Relaxed);
    FRAMES.store(frames, Ordering::Relaxed);
    WEATHER.store(weather, Ordering::Relaxed);
}
