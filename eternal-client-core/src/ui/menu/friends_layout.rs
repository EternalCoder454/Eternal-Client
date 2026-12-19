//! Eternal: the Friends screen's layout, in GUI units, kept apart from the
//! drawing so it can be checked at every window size and GUI scale.
//!
//! The screen is a vanilla header/footer screen: the title and a
//! `TabNavigationBar` on top, the dimmed list panel between the separators,
//! and the footer's button pair.

use crate::ui::friends::FriendView;

/// The title's top edge.
pub const TITLE_Y: f32 = 6.0;
/// The tab bar's top edge, under the title.
pub const TABS_Y: f32 = 19.0;
/// `TabButton`'s height.
pub const TAB_H: f32 = 24.0;
/// The list panel starts under the tab bar.
pub const CONTENT_TOP: f32 = TABS_Y + TAB_H;
/// `HeaderAndFooterLayout`'s footer.
pub const FOOTER_H: f32 = 33.0;
/// A friend's row: a 24px face with a line of name and a line of status.
pub const ROW_H: f32 = 32.0;
pub const FACE: f32 = 24.0;
/// Rows and the search field are as wide as this, or the window less
/// [`SIDE_MARGIN`] each side.
pub const LIST_W: f32 = 280.0;
const SIDE_MARGIN: f32 = 16.0;
/// The row's small action buttons, right-aligned with this gap.
pub const ACTION: f32 = 20.0;
pub const ACTION_GAP: f32 = 2.0;
/// Between the face and the text, and the row's inner padding.
pub const PAD: f32 = 4.0;
/// `AbstractScrollArea.SCROLLBAR_WIDTH`, and its gap from the rows.
const SCROLLBAR_W: f32 = 6.0;
const SCROLLBAR_GAP: f32 = 6.0;
/// The search field over the list, and the gaps around it.
pub const FIELD_H: f32 = 20.0;
pub const FIELD_GAP: f32 = 5.0;
/// `MenuTabBar`'s width cap and margin.
const TABS_MAX_W: f32 = 400.0;
const TABS_MARGIN: f32 = 28.0;
/// The footer's two buttons: vanilla's 150 wide with an 8 gap, narrower
/// when the window is.
const FOOTER_BTN_W: f32 = 150.0;
const FOOTER_GAP: f32 = 8.0;
/// The Add Friend tab's column.
pub const FORM_W: f32 = 200.0;

/// `MenuTabBar.arrangeElements`: the bar's left edge and each tab's width,
/// rounded to even GUI px, for `n` tabs across a `gui_w` wide window.
pub fn tab_bar(gui_w: f32, n: usize) -> (f32, f32) {
    let even = |v: f32| (v.floor() / 2.0).ceil() * 2.0;
    let tabs_w = gui_w.min(TABS_MAX_W) - TABS_MARGIN;
    (even((gui_w - tabs_w) / 2.0), even(tabs_w / n as f32))
}

/// The list column's left edge and width.
pub fn list_column(gui_w: f32) -> (f32, f32) {
    let w = LIST_W.min(gui_w - 2.0 * SIDE_MARGIN).floor();
    (((gui_w - w) / 2.0).floor(), w)
}

/// The list's scrollbar track, right of the rows while the window has room,
/// else at its edge.
pub fn scrollbar_x(gui_w: f32, list_x: f32, list_w: f32) -> f32 {
    (list_x + list_w + SCROLLBAR_GAP).min(gui_w - SCROLLBAR_W - 2.0)
}

/// The footer's two buttons: the first one's left edge, and each's width.
pub fn footer_pair(gui_w: f32) -> (f32, f32) {
    let w = FOOTER_BTN_W.min(((gui_w - 2.0 * SIDE_MARGIN - FOOTER_GAP) / 2.0).floor());
    (((gui_w - (2.0 * w + FOOTER_GAP)) / 2.0).floor(), w)
}

pub const FOOTER_STEP: f32 = FOOTER_GAP;

/// The left edges of a row's `n` action buttons, right-aligned in a row
/// from `row_x`, `row_w` wide.
pub fn actions(row_x: f32, row_w: f32, n: usize) -> Vec<f32> {
    let right = row_x + row_w - PAD;
    (0..n)
        .map(|i| right - (n - i) as f32 * ACTION - (n - 1 - i) as f32 * ACTION_GAP)
        .collect()
}

/// Where a row's text starts, and how wide it may be so it stays clear of
/// `n` action buttons.
pub fn row_text(row_x: f32, row_w: f32, n: usize) -> (f32, f32) {
    let x = row_x + PAD + FACE + PAD + 2.0;
    let end = actions(row_x, row_w, n)
        .first()
        .copied()
        .unwrap_or(row_x + row_w)
        - PAD;
    (x, (end - x).max(0.0))
}

/// The top of a block `h` tall, centred in `area_h` from `area_top` but a
/// little above the middle, as vanilla lays out a screen's body.
pub fn stack_top(area_top: f32, area_h: f32, h: f32) -> f32 {
    (area_top + ((area_h - h) * 0.4).max(4.0)).floor()
}

/// The friends whose names hold `query`, ignoring case.
pub fn filter<'a>(friends: &'a [FriendView], query: &str) -> Vec<&'a FriendView> {
    let query = query.trim().to_lowercase();
    friends
        .iter()
        .filter(|f| query.is_empty() || f.name.to_lowercase().contains(&query))
        .collect()
}

/// `text` cut to `max_w` with an ellipsis (`StringWidget::setMaxWidth`).
pub fn ellipsize(text: &str, max_w: f32, width: &dyn Fn(&str) -> f32) -> String {
    if width(text) <= max_w {
        return text.to_owned();
    }
    // The longest prefix that fits with the dots, found by halving: long
    // descriptions are cut every frame, and dropping one character at a
    // time measured each prefix again.
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).skip(1).collect();
    let fits = |n: usize| {
        let end = if n == 0 { 0 } else { ends[n - 1] };
        width(&format!("{}...", &text[..end])) <= max_w
    };
    if !fits(0) {
        return String::new();
    }
    let (mut lo, mut hi) = (0, ends.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let end = if lo == 0 { 0 } else { ends[lo - 1] };
    format!("{}...", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::friends::FriendStatus;

    /// The vanilla font's widest common glyph is 6 px with its spacing.
    fn width(text: &str) -> f32 {
        text.chars().count() as f32 * 6.0
    }

    /// Gui widths from the smallest vanilla allows (320) up.
    const GUI_WIDTHS: [f32; 6] = [320.0, 341.0, 427.0, 480.0, 640.0, 960.0];

    #[test]
    fn tabs_fit_the_window_and_meet() {
        for gui_w in GUI_WIDTHS {
            let (x, w) = tab_bar(gui_w, 3);
            assert!(x >= 0.0 && x + 3.0 * w <= gui_w, "{gui_w}");
            // "Requests (99)" fits inside a tab with its 4 px label gap.
            assert!(width("Requests (99)") + 8.0 <= w, "{gui_w}");
        }
    }

    #[test]
    fn the_list_and_its_scrollbar_stay_on_screen() {
        for gui_w in GUI_WIDTHS {
            let (x, w) = list_column(gui_w);
            assert!(x >= SIDE_MARGIN - 1.0 && x + w <= gui_w - SIDE_MARGIN + 1.0);
            let bar = scrollbar_x(gui_w, x, w);
            assert!(bar + SCROLLBAR_W <= gui_w, "{gui_w}");
            assert!(bar >= x + w - SCROLLBAR_W - PAD, "{gui_w}");
        }
    }

    #[test]
    fn footer_buttons_fit_side_by_side() {
        for gui_w in GUI_WIDTHS {
            let (x, w) = footer_pair(gui_w);
            assert!(x >= 0.0, "{gui_w}");
            assert!(x + 2.0 * w + FOOTER_STEP <= gui_w, "{gui_w}");
            assert!(w >= 120.0, "{gui_w}");
        }
        assert_eq!(footer_pair(640.0), (166.0, 150.0));
    }

    #[test]
    fn row_actions_sit_clear_of_the_name() {
        for gui_w in GUI_WIDTHS {
            let (row_x, row_w) = list_column(gui_w);
            for n in 1..=2 {
                let xs = actions(row_x, row_w, n);
                assert_eq!(xs.len(), n);
                let last = xs[n - 1];
                assert_eq!(last + ACTION, row_x + row_w - PAD);
                for pair in xs.windows(2) {
                    assert_eq!(pair[1] - pair[0], ACTION + ACTION_GAP);
                }
                let (text_x, text_w) = row_text(row_x, row_w, n);
                assert!(text_x + text_w < xs[0], "{gui_w} {n}");
                // A 16-letter name fits beside two buttons.
                assert!(width("WWWWWWWWWWWWWWWW") <= text_w, "{gui_w} {n}");
            }
        }
    }

    #[test]
    fn the_body_sits_in_its_area() {
        assert_eq!(stack_top(40.0, 100.0, 50.0), 60.0);
        // Too tall still starts inside the area.
        assert_eq!(stack_top(40.0, 20.0, 50.0), 44.0);
    }

    #[test]
    fn search_ignores_case_and_blanks() {
        let view = |name: &str| FriendView {
            name: name.into(),
            uuid: String::new(),
            status: FriendStatus::Offline,
            hosting: None,
        };
        let friends = [view("Alex"), view("alexandra"), view("Steve")];
        let names = |q| -> Vec<String> {
            filter(&friends, q)
                .into_iter()
                .map(|f| f.name.clone())
                .collect()
        };
        assert_eq!(names("ALEX"), ["Alex", "alexandra"]);
        assert_eq!(names("  "), ["Alex", "alexandra", "Steve"]);
        assert!(names("zzz").is_empty());
    }

    #[test]
    fn long_text_is_cut_with_an_ellipsis() {
        assert_eq!(ellipsize("Online", 60.0, &width), "Online");
        let cut = ellipsize("Playing in a hosted world", 60.0, &width);
        assert_eq!(cut, "Playing...");
        assert!(width(&cut) <= 60.0);
        assert_eq!(ellipsize("abc", 1.0, &width), "");
    }

    #[test]
    fn ellipsize_keeps_the_longest_prefix_that_fits() {
        // Each prefix length checked against a one-at-a-time cut.
        let text = "Lithium: a mod that optimizes the game's physics, mob AI and chunks";
        for max in 0..(text.len() * 6 + 10) {
            let max = max as f32;
            let slow = {
                let mut cut = text.to_owned();
                if width(&cut) <= max {
                    cut
                } else {
                    loop {
                        if cut.pop().is_none() {
                            break String::new();
                        }
                        let c = format!("{cut}...");
                        if width(&c) <= max {
                            break c;
                        }
                    }
                }
            };
            assert_eq!(ellipsize(text, max, &width), slow, "at {max}");
        }
        // Not cut between a character's bytes.
        assert_eq!(ellipsize("ééééé", 24.0, &width), "é...");
    }
}
