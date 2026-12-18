// SPDX-License-Identifier: GPL-3.0-or-later
//! Eternal: Settings' categories down the left side, in place of the row of
//! tabs across the top. They come in groups (Video, Game, Client); the open
//! one is marked by a strip and its name in the one highlight colour.
//! Experimental sits apart at the bottom, in red.

use super::*;

/// The sidebar's width, in GUI pixels.
pub const SIDEBAR_W: f32 = 96.0;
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
            // Eternal: General holds sound, language and key binds too, so
            // the heading isn't "Video".
            "Display & Sound",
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
                VideoTab::Discord,
                VideoTab::Friends,
                VideoTab::Telemetry,
                VideoTab::Profiles,
            ]),
        ),
        ("", pick(&[VideoTab::Experimental])),
    ]
}

impl VideoTab {
    /// The category's colour: one highlight for every category, so the
    /// sidebar stays calm; Experimental alone keeps red, as a warning.
    pub fn color(self) -> [f32; 4] {
        if self == Self::Experimental {
            common::rgb(0xFF5555)
        } else {
            ACCENT
        }
    }
}

/// What drawing the sidebar left behind.
pub struct Sidebar {
    /// Where the options column may start.
    pub right: f32,
    pub hovered: bool,
    /// The category clicked this frame.
    pub clicked: Option<VideoTab>,
}

/// Draws the sidebar from `top` down to `bottom`, the open category marked.
pub fn push_sidebar(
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
            crate::ui::harness_buttons::note(tab.name(), area);
            let hovered = common::hit_test(cursor, area);
            out.hovered |= hovered;
            // Eternal: each tab is a named group (`tab/video`).
            eternal_gui::group(elements, &format!("tab/{}", eternal_gui::slug(tab.name())));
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
            if is_open {
                elements.push(MenuElement::Rect {
                    x,
                    y,
                    w: px(STRIP_W),
                    h: entry_h,
                    corner_radius: 0.0,
                    color,
                });
            }
            let name = eternal_text::lang::ui_str(tab.name());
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
    eternal_gui::group_end(elements);
    out
}
