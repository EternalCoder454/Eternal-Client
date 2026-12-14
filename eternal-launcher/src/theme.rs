//! The launcher's colours, in one place. They follow Prism Launcher's dark
//! theme, read off its window (the palette, not its code), and the shapes
//! are flat with a 4 px radius like Prism's.

use gpui::{Hsla, rgb, rgba};

/// Main background.
pub const BACKGROUND: u32 = 0x1b1c1f;
/// Toolbar and title bar.
pub const TOOLBAR: u32 = 0x202124;
/// Side panels, menus, dialogs and fields.
pub const PANEL: u32 = 0x222326;
/// Separator lines and borders.
pub const SEPARATOR: u32 = 0x2d2e31;
/// Flat buttons, and their hover.
pub const BUTTON: u32 = 0x2b2c30;
pub const BUTTON_HOVER: u32 = 0x36373c;

pub const TEXT: u32 = 0xffffff;
/// Secondary text.
pub const MUTED: u32 = 0xb4b6ba;
/// Group headers, and quieter text such as log targets.
pub const HEADER: u32 = 0xa9abaf;
/// Debug lines and timestamps: the faintest text that still reads on
/// [`BACKGROUND`] (about 4:1 and 5:1).
pub const FAINT: u32 = 0x8a8c91;
pub const TIME: u32 = 0x7a7c81;

/// Selection and accent blue, hovered, and pressed.
pub const ACCENT: u32 = 0x3d8fd6;
pub const ACCENT_HOVER: u32 = 0x4a9be0;
pub const ACCENT_DARK: u32 = 0x2f74b3;

pub const DANGER: u32 = 0xe5534b;
/// Red text in the log: a little lighter than [`DANGER`] to read as text.
pub const ERROR_TEXT: u32 = 0xf0706a;
pub const DANGER_BACKGROUND: u32 = 0x4a2224;
pub const WARNING: u32 = 0xe3a93b;
pub const SUCCESS: u32 = 0x57c78a;
/// Log lines at INFO.
pub const INFO_TEXT: u32 = 0xe6e7e9;

/// Corner radius of buttons, fields and panels, in px.
pub const RADIUS: f32 = 4.;

/// `colour` at `alpha` (0 to 255).
pub fn alpha(colour: u32, alpha: u8) -> Hsla {
    rgba((colour << 8) | u32::from(alpha)).into()
}

/// A faint white wash, for hovering over anything.
pub fn hover_wash() -> Hsla {
    rgba(0xffffff1a).into()
}

/// Solid `colour`.
pub fn solid(colour: u32) -> Hsla {
    rgb(colour).into()
}

pub fn border() -> Hsla {
    solid(SEPARATOR)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: u32) -> f32 {
        let ch = |shift: u32| {
            let v = ((c >> shift) & 0xff) as f32 / 255.;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_reads_on_the_background() {
        for (name, colour, min) in [
            ("text", TEXT, 12.),
            ("muted", MUTED, 7.),
            ("header", HEADER, 6.),
            ("faint", FAINT, 4.5),
            ("time", TIME, 3.5),
            ("error", ERROR_TEXT, 4.5),
            ("warning", WARNING, 7.),
            ("success", SUCCESS, 7.),
            ("accent text", ACCENT_HOVER, 4.5),
        ] {
            let c = contrast(colour, BACKGROUND);
            assert!(c >= min, "{name} has contrast {c:.2}, wanted {min}");
        }
    }
}
