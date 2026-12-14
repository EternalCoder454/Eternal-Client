// Eternal: small drawing helpers shared by the Modrinth screens.
// GPL-3.0-or-later.

use crate::renderer::pipelines::menu_overlay::MenuElement;
use crate::ui::common::{self, WHITE};

pub(super) const GREY: [f32; 4] = [0.72, 0.72, 0.72, 1.0];
pub(super) const DIM: [f32; 4] = [0.55, 0.55, 0.55, 1.0];
pub(super) const GREEN: [f32; 4] = [0.33, 0.87, 0.33, 1.0];
pub(super) const YELLOW: [f32; 4] = [1.0, 0.85, 0.3, 1.0];
pub(super) const RED: [f32; 4] = [1.0, 0.4, 0.4, 1.0];
pub(super) const LINK: [f32; 4] = [0.45, 0.68, 1.0, 1.0];

/// `text` cut with an ellipsis to fit `width`.
pub(super) fn fit(text: &str, width: f32, fs: f32, measure: common::TextWidthFn) -> String {
    if measure(text, fs) <= width {
        return text.to_owned();
    }
    let mut out = text.to_owned();
    while !out.is_empty() && measure(&format!("{out}..."), fs) > width {
        out.pop();
    }
    format!("{}...", out.trim_end())
}

/// A small toggle button: a filled box with centred text. True when hovered.
#[allow(clippy::too_many_arguments)]
pub(super) fn chip(
    elements: &mut Vec<MenuElement>,
    cursor: (f32, f32),
    rect: [f32; 4],
    fs: f32,
    label: &str,
    selected: bool,
) -> bool {
    let [x, y, w, h] = rect;
    let hovered = common::hit_test(cursor, rect);
    #[cfg(feature = "test-harness")]
    crate::harness::buttons::note(label, rect);
    let fill = match (selected, hovered) {
        (true, true) => [0.36, 0.62, 0.36, 0.95],
        (true, false) => [0.27, 0.50, 0.27, 0.95],
        (false, true) => [0.34, 0.34, 0.38, 0.95],
        (false, false) => [0.16, 0.16, 0.19, 0.92],
    };
    elements.push(MenuElement::Rect {
        x: x - 1.0,
        y: y - 1.0,
        w: w + 2.0,
        h: h + 2.0,
        corner_radius: 0.0,
        color: [1.0, 1.0, 1.0, if selected { 0.45 } else { 0.18 }],
    });
    elements.push(MenuElement::Rect {
        x,
        y,
        w,
        h,
        corner_radius: 0.0,
        color: fill,
    });
    elements.push(MenuElement::Text {
        x: x + w / 2.0,
        y: y + (h - fs) / 2.0,
        text: label.to_owned(),
        scale: fs,
        color: WHITE,
        centered: true,
    });
    hovered
}

/// A filled progress bar.
pub(super) fn progress_bar(elements: &mut Vec<MenuElement>, rect: [f32; 4], fraction: f32) {
    let [x, y, w, h] = rect;
    elements.push(MenuElement::Rect {
        x,
        y,
        w,
        h,
        corner_radius: 0.0,
        color: [0.0, 0.0, 0.0, 0.7],
    });
    elements.push(MenuElement::Rect {
        x,
        y,
        w: w * fraction.clamp(0.0, 1.0),
        h,
        corner_radius: 0.0,
        color: [0.33, 0.78, 0.33, 1.0],
    });
}

/// A bordered dark panel.
pub(super) fn panel(elements: &mut Vec<MenuElement>, rect: [f32; 4], gs: f32) {
    let [x, y, w, h] = rect;
    elements.push(MenuElement::Rect {
        x: x - gs,
        y: y - gs,
        w: w + 2.0 * gs,
        h: h + 2.0 * gs,
        corner_radius: 0.0,
        color: [1.0, 1.0, 1.0, 0.18],
    });
    elements.push(MenuElement::Rect {
        x,
        y,
        w,
        h,
        corner_radius: 0.0,
        color: [0.06, 0.06, 0.07, 0.88],
    });
}

/// Draws `text` at `(x, y)`.
pub(super) fn text(
    elements: &mut Vec<MenuElement>,
    x: f32,
    y: f32,
    fs: f32,
    color: [f32; 4],
    text: impl Into<String>,
) {
    elements.push(MenuElement::Text {
        x,
        y,
        text: text.into(),
        scale: fs,
        color,
        centered: false,
    });
}

/// A downloads figure, "1.2M downloads".
pub(super) fn downloads(n: u64) -> String {
    format!("{} downloads", crate::modrinth::api::short_count(n))
}
