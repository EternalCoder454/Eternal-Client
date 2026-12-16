//! Eternal: the look of the book screens: an open book with a page on each
//! side (the vanilla page picture, the left one mirrored), the formatting
//! toolbar over a selection, and the list of book files to import.

use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use eternal_text::text::{TextSpan, legacy_rgb};

use crate::ui::book_format::{COLORS, Format};
use crate::ui::common::{self, hit_test};

/// The vanilla page picture's size, in gui units.
pub const IMAGE: f32 = 192.0;
/// Where the right page's picture starts, from the spread's left. Less than
/// `IMAGE`, so the two pictures' frames meet in the middle.
pub const RIGHT_X: f32 = 152.0;
/// The whole spread's width.
pub const SPREAD_W: f32 = RIGHT_X + IMAGE;
/// Where each page's text starts, from the spread's left.
pub const TEXT_X: [f32; 2] = [41.0, RIGHT_X + 36.0];
/// The text's width, as in vanilla.
pub const TEXT_WIDTH: f32 = 114.0;
/// The turn buttons' places, from the spread's left.
pub const BACK_X: f32 = 43.0;
pub const FORWARD_X: f32 = RIGHT_X + 116.0;

/// The spread's left edge, in gui units.
pub fn left(screen_w: f32, gs: f32) -> f32 {
    ((common::gui_size(screen_w, gs) - SPREAD_W) / 2.0)
        .floor()
        .max(0.0)
}

/// Draws both pages: the right one as it is, the left one mirrored.
pub fn push_background(elements: &mut Vec<MenuElement>, left: f32, top: f32, gs: f32) {
    elements.push(MenuElement::SubImage {
        x: left * gs,
        y: top * gs,
        w: IMAGE * gs,
        h: IMAGE * gs,
        sprite: SpriteId::BookBackground,
        src_rect: [1.0, 0.0, 0.0, 1.0],
        tint: common::WHITE,
    });
    elements.push(MenuElement::Image {
        x: (left + RIGHT_X) * gs,
        y: top * gs,
        w: IMAGE * gs,
        h: IMAGE * gs,
        sprite: SpriteId::BookBackground,
        tint: common::WHITE,
    });
}

/// The toolbar's size, in gui units.
pub const TOOLBAR_W: f32 = 101.0;
pub const TOOLBAR_H: f32 = 46.0;

/// The buttons of the style row: label spans and what they do.
fn style_buttons() -> [(TextSpan, Format); 6] {
    let mut bold = TextSpan::new("B".into(), common::WHITE);
    bold.bold = true;
    let mut italic = TextSpan::new("I".into(), common::WHITE);
    italic.italic = true;
    let mut underline = TextSpan::new("U".into(), common::WHITE);
    underline.underline = true;
    let mut strike = TextSpan::new("S".into(), common::WHITE);
    strike.strikethrough = true;
    let obfuscated = TextSpan::new("?".into(), common::WHITE);
    let reset = TextSpan::new("R".into(), common::rgb(0xff8888));
    [
        (bold, Format::Bold),
        (italic, Format::Italic),
        (underline, Format::Underline),
        (strike, Format::Strike),
        (obfuscated, Format::Obfuscated),
        (reset, Format::Reset),
    ]
}

/// Where to put the toolbar for a selection that starts at pixel `x` and
/// spans `top..bottom` down the page: above it, or below when there is no
/// room.
pub fn toolbar_rect(x: f32, top: f32, bottom: f32, gs: f32, screen: (f32, f32)) -> [f32; 4] {
    let (w, h) = (TOOLBAR_W * gs, TOOLBAR_H * gs);
    let mut ty = top - h - 2.0 * gs;
    if ty < 0.0 {
        ty = bottom + 2.0 * gs;
    }
    let tx = x.clamp(0.0, (screen.0 - w).max(0.0));
    [tx, ty.min((screen.1 - h).max(0.0)), w, h]
}

/// Draws the formatting toolbar in `rect`; `active` says which formats the
/// selection already has. Returns the format a click picked.
#[allow(clippy::too_many_arguments)]
pub fn push_toolbar(
    elements: &mut Vec<MenuElement>,
    rect: [f32; 4],
    gs: f32,
    fs: f32,
    cursor: (f32, f32),
    clicked: bool,
    active: &dyn Fn(Format) -> bool,
) -> Option<Format> {
    let [x, y, w, h] = rect;
    elements.push(MenuElement::Rect {
        x: x - gs,
        y: y - gs,
        w: w + 2.0 * gs,
        h: h + 2.0 * gs,
        corner_radius: 0.0,
        color: [0.0, 0.0, 0.0, 0.85],
    });
    elements.push(MenuElement::Rect {
        x,
        y,
        w,
        h,
        corner_radius: 0.0,
        color: common::rgb(0x373737),
    });
    let mut picked = None;
    let pad = 3.0 * gs;
    for (i, (span, format)) in style_buttons().into_iter().enumerate() {
        let bx = x + pad + i as f32 * 16.0 * gs;
        let by = y + pad;
        let rect = [bx, by, 15.0 * gs, 14.0 * gs];
        let hovered = hit_test(cursor, rect);
        let on = active(format);
        elements.push(MenuElement::Rect {
            x: bx,
            y: by,
            w: rect[2],
            h: rect[3],
            corner_radius: 0.0,
            color: if on {
                common::rgb(0x8b8b8b)
            } else if hovered {
                common::rgb(0x6b6b6b)
            } else {
                common::rgb(0x4a4a4a)
            },
        });
        elements.push(MenuElement::McText {
            x: bx + 5.0 * gs,
            y: by + 3.0 * gs,
            spans: vec![span],
            scale: fs,
            centered: false,
            shadow: true,
        });
        if clicked && hovered {
            picked = Some(format);
        }
    }
    for (i, code) in COLORS.into_iter().enumerate() {
        let (col, row) = (i % 8, i / 8);
        let sx = x + pad + col as f32 * 12.0 * gs - 0.0;
        let sy = y + pad + 17.0 * gs + row as f32 * 12.0 * gs;
        let rect = [sx, sy, 11.0 * gs, 11.0 * gs];
        let hovered = hit_test(cursor, rect);
        let on = active(Format::Color(code));
        if on || hovered {
            elements.push(MenuElement::Rect {
                x: sx - gs,
                y: sy - gs,
                w: 13.0 * gs,
                h: 13.0 * gs,
                corner_radius: 0.0,
                color: common::WHITE,
            });
        }
        elements.push(MenuElement::Rect {
            x: sx,
            y: sy,
            w: rect[2],
            h: rect[3],
            corner_radius: 0.0,
            color: common::rgb(legacy_rgb(code).unwrap_or(0xffffff)),
        });
        if clicked && hovered {
            picked = Some(Format::Color(code));
        }
    }
    picked
}

/// What the import list did this frame.
pub enum PickerAction {
    None,
    Close,
    Pick(String),
}

/// Draws a list of `files` over the book and takes a click on one. `first`
/// is the index the list starts at (it scrolls with the wheel or arrows).
#[allow(clippy::too_many_arguments)]
pub fn push_file_picker(
    elements: &mut Vec<MenuElement>,
    left: f32,
    top: f32,
    gs: f32,
    fs: f32,
    cursor: (f32, f32),
    clicked: bool,
    files: &[String],
    first: usize,
    width: &dyn Fn(&str) -> f32,
) -> PickerAction {
    const ROWS: usize = 10;
    let panel = [
        (left + 40.0) * gs,
        (top + 24.0) * gs,
        264.0 * gs,
        146.0 * gs,
    ];
    elements.push(MenuElement::Rect {
        x: panel[0] - gs,
        y: panel[1] - gs,
        w: panel[2] + 2.0 * gs,
        h: panel[3] + 2.0 * gs,
        corner_radius: 0.0,
        color: [0.0, 0.0, 0.0, 0.9],
    });
    elements.push(MenuElement::Rect {
        x: panel[0],
        y: panel[1],
        w: panel[2],
        h: panel[3],
        corner_radius: 0.0,
        color: common::rgb(0x2b2b2b),
    });
    let text = |elements: &mut Vec<MenuElement>, s: &str, x: f32, y: f32, color| {
        elements.push(MenuElement::McText {
            x,
            y,
            spans: vec![TextSpan::new(s.to_owned(), color)],
            scale: fs,
            centered: false,
            shadow: true,
        });
    };
    text(
        elements,
        "Import a book (Esc to cancel)",
        panel[0] + 6.0 * gs,
        panel[1] + 5.0 * gs,
        common::WHITE,
    );
    if files.is_empty() {
        text(
            elements,
            "No .txt files in the books folder.",
            panel[0] + 6.0 * gs,
            panel[1] + 24.0 * gs,
            [0.75, 0.75, 0.75, 1.0],
        );
    }
    let mut action = PickerAction::None;
    for (row, name) in files.iter().skip(first).take(ROWS).enumerate() {
        let ry = panel[1] + (18.0 + row as f32 * 12.0) * gs;
        let rect = [panel[0] + 4.0 * gs, ry, panel[2] - 8.0 * gs, 11.0 * gs];
        let hovered = hit_test(cursor, rect);
        if hovered {
            elements.push(MenuElement::Rect {
                x: rect[0],
                y: rect[1],
                w: rect[2],
                h: rect[3],
                corner_radius: 0.0,
                color: common::rgb(0x555555),
            });
        }
        let mut shown = name.clone();
        while width(&shown) > 250.0 && shown.pop().is_some() {}
        text(
            elements,
            &shown,
            rect[0] + 2.0 * gs,
            ry + 2.0 * gs,
            common::WHITE,
        );
        if clicked && hovered {
            action = PickerAction::Pick(name.clone());
        }
    }
    if files.len() > ROWS {
        text(
            elements,
            &format!(
                "{}-{} of {}",
                first + 1,
                (first + ROWS).min(files.len()),
                files.len()
            ),
            panel[0] + 6.0 * gs,
            panel[1] + 136.0 * gs,
            [0.75, 0.75, 0.75, 1.0],
        );
    }
    if clicked && !hit_test(cursor, panel) {
        action = PickerAction::Close;
    }
    action
}

/// How many rows the picker shows.
pub const PICKER_ROWS: usize = 10;
