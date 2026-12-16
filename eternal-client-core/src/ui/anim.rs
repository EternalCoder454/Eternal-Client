//! Eternal: small UI animations, all short enough never to hold up a click:
//! button highlights fade in and out ([`hover_mix`]), the wheel glides lists
//! instead of jumping them ([`Glide`]), and a menu screen fades in as it
//! opens ([`fade`]). Containers open at once, as in vanilla.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use eternal_render::renderer::pipelines::menu_overlay::MenuElement;

/// How long a highlight takes to come up, and to go.
const HOVER_IN: Duration = Duration::from_millis(80);
const HOVER_OUT: Duration = Duration::from_millis(160);
/// How long a menu screen takes to fade in, and the opacity it starts at, so
/// going from one menu to the next doesn't blink.
pub const OPEN: Duration = Duration::from_millis(130);
const OPEN_FROM: f32 = 0.3;
/// The wheel's glide: the share of the remaining distance left after this
/// long. About 120 ms to settle.
const GLIDE_TIME_CONSTANT: f32 = 0.035;

thread_local! {
    /// Each highlight's progress (0 to 1) and when it last moved, by the
    /// widget's rectangle in whole pixels.
    static HOVERS: RefCell<HashMap<[i32; 4], (f32, Instant)>> = RefCell::new(HashMap::new());
}

/// How far a widget at `rect` has faded towards its highlight, 0 to 1. Its
/// progress is kept by its rectangle; one that stays unseen for a while
/// starts from nothing again.
pub fn hover_mix(rect: [f32; 4], hovered: bool) -> f32 {
    let key = rect.map(|v| v.round() as i32);
    let now = Instant::now();
    HOVERS.with_borrow_mut(|hovers| {
        if hovers.len() > 512 {
            hovers.retain(|_, (_, at)| now.duration_since(*at) < Duration::from_secs(1));
        }
        let (mix, at) = hovers.entry(key).or_insert((0.0, now));
        // A widget unseen for longer than a frame or two picks up where it
        // was, not where the time since would have taken it.
        let elapsed = now.duration_since(*at).min(Duration::from_millis(50));
        let step = |time: Duration| elapsed.as_secs_f32() / time.as_secs_f32();
        *mix = if hovered {
            (*mix + step(HOVER_IN)).min(1.0)
        } else {
            (*mix - step(HOVER_OUT)).max(0.0)
        };
        *at = now;
        ease(*mix)
    })
}

/// Ease-out: quick to start, gentle to land.
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(2)
}

/// The opacity of a menu screen opened at `opened`.
pub fn open_alpha(opened: Instant) -> f32 {
    let t = opened.elapsed().as_secs_f32() / OPEN.as_secs_f32();
    if t >= 1.0 {
        return 1.0;
    }
    OPEN_FROM + (1.0 - OPEN_FROM) * ease(t)
}

/// Multiplies every element's opacity by `alpha`, except what covers the
/// whole `screen` (a menu's dimmed or blurred backdrop), which stays as it
/// is so moving between menus doesn't flicker the world behind them.
pub fn fade(elements: &mut [MenuElement], alpha: f32, screen: (f32, f32)) {
    let covers = |x: f32, y: f32, w: f32, h: f32| {
        x <= 0.0 && y <= 0.0 && x + w >= screen.0 && y + h >= screen.1
    };
    let dim = |color: &mut [f32; 4]| color[3] *= alpha;
    for element in elements {
        match element {
            MenuElement::Rect {
                x, y, w, h, color, ..
            } if !covers(*x, *y, *w, *h) => dim(color),
            MenuElement::GradientRect {
                x,
                y,
                w,
                h,
                color_top,
                color_bottom,
                ..
            } if !covers(*x, *y, *w, *h) => {
                dim(color_top);
                dim(color_bottom);
            }
            MenuElement::Image {
                x, y, w, h, tint, ..
            }
            | MenuElement::TiledImage {
                x, y, w, h, tint, ..
            }
            | MenuElement::FrostedRect {
                x, y, w, h, tint, ..
            } if !covers(*x, *y, *w, *h) => dim(tint),
            MenuElement::Text { color, .. }
            | MenuElement::TextFlat { color, .. }
            | MenuElement::Icon { color, .. } => dim(color),
            MenuElement::ImageInvert { tint, .. }
            | MenuElement::SubImage { tint, .. }
            | MenuElement::NineSlice { tint, .. }
            | MenuElement::ItemIcon { tint, .. }
            | MenuElement::SkinFace { tint, .. } => dim(tint),
            MenuElement::TextSpans { spans, .. }
            | MenuElement::McText { spans, .. }
            | MenuElement::McTextRotated { spans, .. } => {
                for span in spans {
                    dim(&mut span.color);
                    if let Some(shadow) = &mut span.shadow_color {
                        dim(shadow);
                    }
                }
            }
            _ => {}
        }
    }
}

/// A list's scroll, eased: the wheel adds to the distance still to go, and
/// each frame covers a share of it.
#[derive(Debug)]
pub struct Glide {
    remaining: f32,
    at: Instant,
}

impl Default for Glide {
    fn default() -> Self {
        Self {
            remaining: 0.0,
            at: Instant::now(),
        }
    }
}

impl Glide {
    pub fn push(&mut self, distance: f32) {
        if self.remaining == 0.0 {
            self.at = Instant::now();
        }
        self.remaining += distance;
    }

    /// This frame's share of the distance left.
    pub fn step(&mut self) -> f32 {
        let now = Instant::now();
        let dt = now.duration_since(self.at).as_secs_f32().min(0.1);
        self.at = now;
        if self.remaining.abs() < 0.5 {
            return std::mem::take(&mut self.remaining);
        }
        let share = self.remaining * (1.0 - (-dt / GLIDE_TIME_CONSTANT).exp());
        self.remaining -= share;
        share
    }

    pub fn clear(&mut self) {
        self.remaining = 0.0;
    }

    /// Whether the glide is still pushing towards `sign`'s side.
    pub fn heading(&self, sign: f32) -> bool {
        self.remaining * sign > 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_covers_the_whole_distance_and_no_more() {
        let mut glide = Glide::default();
        glide.push(100.0);
        let mut moved = 0.0;
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(2));
            moved += glide.step();
        }
        assert!((moved - 100.0).abs() < 1e-3, "{moved}");
        assert_eq!(glide.step(), 0.0);
    }

    #[test]
    fn a_fade_leaves_the_backdrop_alone() {
        let mut elements = vec![
            MenuElement::Rect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 50.0,
                corner_radius: 0.0,
                color: [0.0, 0.0, 0.0, 0.5],
            },
            MenuElement::Rect {
                x: 10.0,
                y: 10.0,
                w: 20.0,
                h: 20.0,
                corner_radius: 0.0,
                color: [1.0; 4],
            },
        ];
        fade(&mut elements, 0.5, (100.0, 50.0));
        let alphas: Vec<f32> = elements
            .iter()
            .map(|e| match e {
                MenuElement::Rect { color, .. } => color[3],
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(alphas, [0.5, 0.5]);
        assert_eq!(open_alpha(Instant::now() - OPEN), 1.0);
    }
}
