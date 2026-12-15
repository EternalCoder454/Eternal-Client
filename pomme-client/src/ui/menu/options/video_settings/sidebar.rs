// SPDX-License-Identifier: GPL-3.0-or-later
//! Eternal: Settings' categories down the left side, in place of the row of
//! tabs across the top. They come in groups (Video, Game, Client), each with
//! a colour of its own, vanilla's formatting colours, shown as a strip
//! beside its name and as the name's colour while it is open. Experimental
//! sits apart at the bottom, in red.

use super::*;

/// The sidebar's width, in GUI pixels.
pub(super) const SIDEBAR_W: f32 = 96.0;
const ENTRY_H: f32 = 16.0;
const MIN_ENTRY_H: f32 = 12.0;
const ENTRY_GAP: f32 = 1.0;
const SECTION_H: f32 = 12.0;
const STRIP_W: f32 = 2.0;

/// The sidebar's groups, in order: a heading and its categories.
fn sections() -> Vec<(&'static str, Vec<VideoTab>)> {
    let all = VideoTab::all();
    let pick = |tabs: &[VideoTab]| -> Vec<VideoTab> {
        tabs.iter().copied().filter(|t| all.contains(t)).collect()
    };
    vec![
        (
            "Video",
            pick(&[
                VideoTab::General,
                VideoTab::Quality,
                VideoTab::Performance,
                VideoTab::Shaders,
            ]),
        ),
        (
            "Game",
            pick(&[
                VideoTab::Controls,
                VideoTab::Chat,
                VideoTab::Accessibility,
                VideoTab::Voice,
            ]),
        ),
        (
            "Client",
            pick(&[
                VideoTab::Zoom,
                VideoTab::Plugins,
                VideoTab::Profiles,
                VideoTab::Updates,
            ]),
        ),
        ("", pick(&[VideoTab::Experimental])),
    ]
}

impl VideoTab {
    /// The category's colour: one of vanilla's formatting colours.
    pub(super) fn color(self) -> [f32; 4] {
        common::rgb(match self {
            Self::General => 0x55FFFF,       // aqua
            Self::Quality => 0x55FF55,       // green
            Self::Performance => 0xFFAA00,   // gold
            Self::Shaders => 0xFF55FF,       // light purple
            Self::Controls => 0x5555FF,      // blue
            Self::Chat => 0xFFFF55,          // yellow
            Self::Accessibility => 0x00AAAA, // dark aqua
            Self::Voice => 0x00AA00,         // dark green
            Self::Zoom => 0xAA0000,          // dark red
            Self::Plugins => 0xAA00AA,       // purple
            Self::Profiles => 0xAAAAAA,      // grey
            Self::Updates => 0xFFFFFF,       // white
            Self::Experimental => 0xFF5555,  // red
        })
    }
}

/// What drawing the sidebar left behind.
pub(super) struct Sidebar {
    /// Where the options column may start.
    pub right: f32,
    pub hovered: bool,
    /// The category clicked this frame.
    pub clicked: Option<VideoTab>,
}

/// Draws the sidebar from `top` down to `bottom`, the open category marked.
pub(super) fn push_sidebar(
    elements: &mut Vec<MenuElement>,
    open: VideoTab,
    cursor: (f32, f32),
    clicked: bool,
    gs: f32,
    top: f32,
    bottom: f32,
) -> Sidebar {
    let px = |v: f32| v * gs;
    let fs = common::FONT_SIZE * gs;
    let sections = sections();
    let entries: usize = sections.iter().map(|(_, tabs)| tabs.len()).sum();
    let headings = sections
        .iter()
        .filter(|(t, tabs)| !t.is_empty() && !tabs.is_empty())
        .count();
    // Experimental keeps a gap of a heading above it.
    let fixed = px(SECTION_H) * (headings + 1) as f32 + px(ENTRY_GAP) * entries as f32;
    let entry_h =
        ((bottom - top - fixed) / entries.max(1) as f32).clamp(px(MIN_ENTRY_H), px(ENTRY_H));
    let x = px(MARGIN);
    let w = px(SIDEBAR_W);
    let text_y = |y: f32, h: f32| y + (h - fs) / 2.0 + px(1.0);
    let mut out = Sidebar {
        right: x + w,
        hovered: false,
        clicked: None,
    };
    let mut y = top;
    for (title, tabs) in &sections {
        if tabs.is_empty() {
            continue;
        }
        if !title.is_empty() {
            elements.push(MenuElement::Text {
                x: x + px(2.0),
                y: y + px(SECTION_H) - fs - px(1.0),
                text: (*title).into(),
                scale: fs,
                color: HEADER,
                centered: false,
            });
        }
        y += px(SECTION_H);
        for &tab in tabs {
            let area = [x, y, w, entry_h];
            #[cfg(feature = "test-harness")]
            crate::harness::buttons::note(tab.name(), area);
            let hovered = common::hit_test(cursor, area);
            out.hovered |= hovered;
            let is_open = open == tab;
            let color = tab.color();
            elements.push(MenuElement::Rect {
                x,
                y,
                w,
                h: entry_h,
                corner_radius: 0.0,
                color: if is_open || hovered { ROW_HOVERED } else { ROW },
            });
            let mut strip = color;
            if !is_open {
                strip[3] = 0.55;
            }
            elements.push(MenuElement::Rect {
                x,
                y,
                w: px(STRIP_W),
                h: entry_h,
                corner_radius: 0.0,
                color: strip,
            });
            let name = tab.name();
            elements.push(MenuElement::Text {
                x: x + px(STRIP_W + 5.0),
                y: text_y(y, entry_h),
                text: name.into(),
                scale: fs,
                // Experimental stays red, a warning before it is opened.
                color: if is_open || tab == VideoTab::Experimental {
                    color
                } else if hovered {
                    WHITE
                } else {
                    DIM
                },
                centered: false,
            });
            if hovered && clicked && !is_open {
                out.clicked = Some(tab);
            }
            y += entry_h + px(ENTRY_GAP);
        }
    }
    out
}
