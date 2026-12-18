//! Eternal: the powder snow freeze outline and the spyglass scope, the two
//! camera overlays `Hud.extractCameraOverlays` draws that pomme lacked.

use std::sync::Mutex;
use std::time::Instant;

use eternal_render::renderer::pipelines::menu_overlay::{CameraTexture, MenuElement};

/// `Entity.getTicksRequiredToFreeze`.
const TICKS_TO_FREEZE: i32 = 140;

/// `Entity.getPercentFrozen`.
pub fn percent_frozen(ticks_frozen: i32) -> f32 {
    ticks_frozen.clamp(0, TICKS_TO_FREEZE) as f32 / TICKS_TO_FREEZE as f32
}

/// `Hud.scopeScale`, eased toward 1.125 while scoping and 0.5 otherwise.
static SCOPE: Mutex<(f32, Option<Instant>)> = Mutex::new((0.5, None));

/// `Hud.update`'s scope scale for this frame: `lerp(0.5 * ticks, scale,
/// 1.125)` while scoping in first person, else back to 0.5.
pub fn scope_scale(scoping: bool) -> f32 {
    let Ok(mut state) = SCOPE.lock() else {
        return 0.5;
    };
    let now = Instant::now();
    let ticks = state
        .1
        .map_or(0.0, |last| now.duration_since(last).as_secs_f32() * 20.0);
    state.1 = Some(now);
    state.0 = if scoping {
        let t = (0.5 * ticks).min(1.0);
        state.0 + (1.125 - state.0) * t
    } else {
        0.5
    };
    state.0
}

/// `Hud.extractSpyglassOverlay`'s square, as `(x, y, size)`: the shorter
/// screen side times `scale` capped by how far the long side reaches.
pub fn spyglass_square(w: f32, h: f32, scale: f32) -> (f32, f32, f32) {
    let short = w.min(h);
    let size = (short * (w / short).min(h / short) * scale).floor();
    (((w - size) / 2.0).floor(), ((h - size) / 2.0).floor(), size)
}

/// `Hud.extractSpyglassOverlay`: the scope picture, black around it.
pub fn push_spyglass(elements: &mut Vec<MenuElement>, w: f32, h: f32, scale: f32) {
    let (x, y, size) = spyglass_square(w, h, scale);
    elements.push(MenuElement::CameraTexture {
        which: CameraTexture::SpyglassScope,
        x,
        y,
        w: size,
        h: size,
        alpha: 1.0,
    });
    let black = [0.0, 0.0, 0.0, 1.0];
    let mut fill = |x: f32, y: f32, w: f32, h: f32| {
        if w > 0.0 && h > 0.0 {
            elements.push(MenuElement::Rect {
                x,
                y,
                w,
                h,
                corner_radius: 0.0,
                color: black,
            });
        }
    };
    fill(0.0, y + size, w, h - (y + size));
    fill(0.0, 0.0, w, y);
    fill(0.0, y, x, size);
    fill(x + size, y, w - (x + size), size);
}

/// `Hud.extractTextureOverlay` of `powder_snow_outline.png`.
pub fn push_powder_snow(elements: &mut Vec<MenuElement>, w: f32, h: f32, percent: f32) {
    elements.push(MenuElement::CameraTexture {
        which: CameraTexture::PowderSnowOutline,
        x: 0.0,
        y: 0.0,
        w,
        h,
        alpha: percent,
    });
}

/// `Hud.extractConfusionOverlay`: the nausea picture scaled from twice its
/// size down to 1 about the centre as `strength` rises.
// TODO: vanilla adds it to the frame; this blends it, and skips the
// projection spin `GameRenderer` adds.
pub fn push_nausea(elements: &mut Vec<MenuElement>, w: f32, h: f32, strength: f32) {
    let scale = 2.0 + (1.0 - 2.0) * strength;
    let (dw, dh) = (w * scale, h * scale);
    elements.push(MenuElement::CameraTexture {
        which: CameraTexture::Nausea,
        x: (w - dw) / 2.0,
        y: (h - dh) / 2.0,
        w: dw,
        h: dh,
        alpha: 0.45 * strength,
    });
}

/// The nausea strength for `duration` ticks left: fading out over the last
/// second (an approximation of `getEffectBlendFactor`).
pub fn nausea_strength(duration: Option<i32>) -> f32 {
    duration.map_or(0.0, |d| (d as f32 / 20.0).clamp(0.0, 1.0))
}

/// The low-health warning's edge strength: a heartbeat pulse below 20%
/// health, 0 otherwise or when the setting is off.
pub fn low_health_strength(enabled: bool, health: f32, max_health: f32) -> f32 {
    if !enabled || health <= 0.0 || max_health <= 0.0 || health / max_health >= 0.2 {
        return 0.0;
    }
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    // Eternal: the pulse's phase, in f64, so it stays smooth after days.
    let phase = (START.get_or_init(Instant::now).elapsed().as_secs_f64() * 0.9).fract() as f32;
    0.4 + 0.3 * (phase * std::f32::consts::TAU).sin().mul_add(0.5, 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_health_warns_only_below_a_fifth() {
        assert_eq!(low_health_strength(false, 2.0, 20.0), 0.0);
        assert_eq!(low_health_strength(true, 10.0, 20.0), 0.0);
        assert_eq!(low_health_strength(true, 0.0, 20.0), 0.0);
        assert!(low_health_strength(true, 3.0, 20.0) > 0.0);
    }

    #[test]
    fn frozen_percent_caps_at_a_full_freeze() {
        assert_eq!(percent_frozen(0), 0.0);
        assert_eq!(percent_frozen(70), 0.5);
        assert_eq!(percent_frozen(500), 1.0);
    }

    #[test]
    fn the_scope_is_square_and_centred() {
        let (x, y, size) = spyglass_square(1920.0, 1080.0, 1.125);
        assert_eq!(size, (1080.0f32 * 1.125).floor());
        assert_eq!(x, ((1920.0 - size) / 2.0).floor());
        assert_eq!(y, ((1080.0 - size) / 2.0).floor());
    }
}
