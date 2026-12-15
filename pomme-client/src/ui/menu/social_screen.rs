//! Eternal: vanilla's Social Interactions screen, opened in game with its key
//! (P). A header/footer screen like Friends: the title over All / Hidden /
//! Blocked tabs, a search field, the players in the dimmed panel and Done in
//! the footer. Each row shows the player's face, name and a Hide / Show
//! button. The logic (who is hidden, what a tab lists) is `ui::social`; the
//! layout is `friends_layout`'s.
//!
//! There is no Report button (reporting needs Mojang's services) and the
//! Blocked tab is always empty (the Microsoft block list is out of reach).

use super::friends_layout::{self as layout, FACE, FIELD_GAP, FIELD_H, ROW_H};
use super::*;
use crate::ui::social::{self, SocialPlayer, SocialTab};

/// `ChatFormatting.GRAY`, for the second line and the notes.
const COL_NOTE: [f32; 4] = common::rgb(0xAAAAAA);
/// A hovered row's wash, as the Friends list draws it.
const COL_ROW_HOVER: [f32; 4] = [1.0, 1.0, 1.0, 0.04];
const LIST_PAD: f32 = 4.0;
/// The Hide / Show button's size, in GUI px.
const TOGGLE_W: f32 = 60.0;
const TOGGLE_H: f32 = 20.0;
const TITLE: &str = "Social Interactions";

/// The screen's own state.
pub(super) struct SocialUi {
    pub(super) search: TextFieldState,
    tab: SocialTab,
    /// The players on the server, refreshed every frame the screen shows.
    players: Vec<SocialPlayer>,
    own: uuid::Uuid,
}

impl SocialUi {
    pub(super) fn new(max_search: usize) -> Self {
        Self {
            search: TextFieldState::new(max_search),
            tab: SocialTab::All,
            players: Vec::new(),
            own: uuid::Uuid::nil(),
        }
    }
}

impl MainMenu {
    /// The Social Interactions key's way in: a fresh visit with the search
    /// field focused, as vanilla does.
    pub fn open_social_in_game(&mut self, key_bindings: &KeyBindings) {
        self.server_render_distance = 0;
        self.set_screen(Screen::Social, key_bindings);
        self.scroll_offset = 0.0;
        self.glide.clear();
        self.social_ui.search.clear();
        self.social_ui.tab = SocialTab::All;
        self.focus = None;
        self.focused_field = Some(0);
        self.social_ui.search.set_focused(true);
    }

    #[must_use]
    pub fn is_social_screen(&self) -> bool {
        matches!(self.screen, Screen::Social)
    }

    /// The server's players, handed over by the game before the screen draws.
    pub fn set_social_players(&mut self, players: Vec<SocialPlayer>, own: uuid::Uuid) {
        self.social_ui.players = players;
        self.social_ui.own = own;
    }

    fn select_social_tab(&mut self, tab: SocialTab) {
        self.social_ui.tab = tab;
        self.scroll_offset = 0.0;
        self.glide.clear();
    }

    pub(super) fn build_social(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let gui_w = common::gui_size(screen_w, gs);
        let gui_h = common::gui_size(screen_h, gs);
        let px = |gui: f32| gui * gs;
        let content_top = layout::CONTENT_TOP * gs;
        let content_bottom = (gui_h - layout::FOOTER_H) * gs;

        // Esc lets go of the search first, then leaves.
        if input.escape {
            if self.focused_field.is_some() {
                self.unfocus_current_field();
                self.focused_field = None;
            } else {
                self.set_screen(Screen::Main, key_bindings);
                return empty_result();
            }
        }

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;
        elements.push(MenuElement::Text {
            x: common::gui_half_width(screen_w, gs),
            y: px(layout::TITLE_Y),
            text: TITLE.into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        push_menu_backdrop(
            &mut elements,
            0.0,
            content_top,
            screen_w,
            content_bottom - content_top,
            gs,
        );
        elements.push(MenuElement::Image {
            x: 0.0,
            y: content_bottom,
            w: screen_w,
            h: px(SEP_H),
            sprite: SpriteId::FooterSeparator,
            tint: WHITE,
        });
        self.social_tabs(
            &mut elements,
            &mut any_hovered,
            input,
            (gs, fs, gui_w, screen_w),
            content_top,
            text_width_fn,
        );

        // The search field, then the list under it.
        let (list_x, list_w) = layout::list_column(gui_w);
        let field = [
            px(list_x),
            content_top + px(FIELD_GAP),
            px(list_w),
            px(FIELD_H),
        ];
        self.text_field(
            &mut elements,
            TextTarget::SocialSearch,
            0,
            input,
            field[0],
            field[1],
            field[2],
            field[3],
            fs,
            gs,
            text_width_fn,
        );
        push_field_hint(
            &mut elements,
            &self.social_ui.search,
            self.focused_field == Some(0),
            field[0],
            field[1],
            field[3],
            fs,
            gs,
            "Search...",
        );
        #[cfg(feature = "test-harness")]
        crate::harness::buttons::note("Search...", field);

        let tab = self.social_ui.tab;
        let query = self.social_ui.search.value().to_owned();
        let shown = social::tab_players(tab, &self.social_ui.players, &query);
        let top = field[1] + field[3] + px(FIELD_GAP);
        if shown.is_empty() {
            let (line, hint) = empty_lines(tab, !query.trim().is_empty());
            let cx = common::gui_half_width(screen_w, gs);
            elements.push(MenuElement::Text {
                x: cx,
                y: top + px(12.0),
                text: line.into(),
                scale: fs,
                color: COL_NOTE,
                centered: true,
            });
            if let Some(hint) = hint {
                elements.push(MenuElement::Text {
                    x: cx,
                    y: top + px(12.0) + fs + px(4.0),
                    text: hint.into(),
                    scale: fs,
                    color: COL_NOTE,
                    centered: true,
                });
            }
        } else {
            self.social_rows(
                &mut elements,
                &mut any_hovered,
                input,
                (gs, fs, gui_w, screen_w),
                (top, content_bottom),
                &shown,
                text_width_fn,
            );
        }

        // Footer: Done.
        self.focus_advance(input);
        let mut ctx = self.make_focus_ctx(input);
        ctx.activate &= self.focused_field.is_none();
        let (pair_x, pair_w) = layout::footer_pair(gui_w);
        let btn_h = common::BTN_H * gs;
        let btn_y = content_bottom + (px(layout::FOOTER_H) - btn_h) / 2.0;
        let done_w = px(pair_w * 2.0 + layout::FOOTER_STEP);
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            input.cursor,
            input.clicked,
            px(pair_x),
            btn_y,
            done_w,
            btn_h,
            gs,
            "Done",
            true,
        ) {
            self.set_screen(Screen::Main, key_bindings);
        }
        self.finish_focus(&ctx);

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: (input.clicked && any_hovered) || ctx.fired,
        }
    }

    /// The `TabNavigationBar` under the title, with the header separator
    /// either side of it. `frame` is `(gs, fs, gui_w, screen_w)`.
    fn social_tabs(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        input: &MenuInput,
        frame: (f32, f32, f32, f32),
        content_top: f32,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let (gs, fs, gui_w, screen_w) = frame;
        let px = |gui: f32| gui * gs;
        let (bar_x, tab_w) = layout::tab_bar(gui_w, SocialTab::ALL.len());
        let (y, h, w) = (px(layout::TABS_Y), px(layout::TAB_H), px(tab_w));
        for (i, tab) in SocialTab::ALL.into_iter().enumerate() {
            let label = tab.label();
            let x = px(bar_x + tab_w * i as f32);
            let active = self.social_ui.tab == tab;
            let hovered = common::hit_test(input.cursor, [x, y, w, h]);
            *any_hovered |= hovered && !active;
            #[cfg(feature = "test-harness")]
            crate::harness::buttons::note(label, [x, y, w, h]);
            let sprite = match (active, hovered) {
                (true, true) => SpriteId::TabSelectedHighlighted,
                (true, false) => SpriteId::TabSelected,
                (false, true) => SpriteId::TabHighlighted,
                (false, false) => SpriteId::Tab,
            };
            nine_slice(elements, x, y, w, h, sprite, px(2.0));
            // The selected tab opens onto the panel; the others sit 3 lower.
            let label_top = if active {
                push_menu_backdrop(
                    elements,
                    x + px(2.0),
                    y + px(2.0),
                    w - px(4.0),
                    h - px(2.0),
                    gs,
                );
                0.0
            } else {
                px(3.0)
            };
            elements.push(MenuElement::Text {
                x: x + w / 2.0,
                y: y + label_top + (h - label_top - fs) / 2.0,
                text: label.into(),
                scale: fs,
                color: WHITE,
                centered: true,
            });
            if active {
                let uw = text_width_fn(label, fs).min(w - px(4.0));
                elements.push(MenuElement::Rect {
                    x: x + (w - uw) / 2.0,
                    y: y + h - px(2.0),
                    w: uw,
                    h: gs,
                    corner_radius: 0.0,
                    color: WHITE,
                });
            }
            if input.clicked && hovered && !active {
                self.select_social_tab(tab);
            }
        }
        let start = px(bar_x);
        let end = px(bar_x + tab_w * SocialTab::ALL.len() as f32);
        for (x, w) in [(0.0, start), (end, screen_w - end)] {
            elements.push(MenuElement::Image {
                x,
                y: content_top - px(SEP_H),
                w,
                h: px(SEP_H),
                sprite: SpriteId::HeaderSeparator,
                tint: WHITE,
            });
        }
    }

    /// The scrolling list from `top` to `bottom`. `frame` is
    /// `(gs, fs, gui_w, screen_w)`.
    #[allow(clippy::too_many_arguments)]
    fn social_rows(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        input: &MenuInput,
        frame: (f32, f32, f32, f32),
        (top, bottom): (f32, f32),
        shown: &[SocialPlayer],
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let (gs, fs, gui_w, screen_w) = frame;
        let px = |gui: f32| gui * gs;
        let cursor = input.cursor;
        let h = bottom - top;
        let (list_x, list_w) = layout::list_column(gui_w);
        let (row_x, row_w) = (px(list_x), px(list_w));
        let total = px(LIST_PAD * 2.0) + px(ROW_H) * shown.len() as f32;

        let bar_x = px(layout::scrollbar_x(gui_w, list_x, list_w));
        *any_hovered |= self.drag_scrollbar(input, bar_x, top, h, total, gs, px(16.0));
        let in_list = common::hit_test(cursor, [0.0, top, screen_w, h]);
        self.glide_list(
            in_list,
            -input.scroll_delta * px(ROW_H) / 2.0,
            (total - h).max(0.0),
        );
        let clicked = input.clicked && in_list;
        let on_hidden_tab = self.social_ui.tab == SocialTab::Hidden;

        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: top,
            w: screen_w,
            h,
        });
        let wf = |s: &str| text_width_fn(s, fs);
        let mut toggled = None;
        let mut y = top + px(LIST_PAD) - self.scroll_offset;
        for player in shown {
            let item_h = px(ROW_H);
            if y + item_h <= top || y >= bottom {
                y += item_h;
                continue;
            }
            let rect = [row_x, y, row_w, item_h];
            if in_list && common::hit_test(cursor, rect) {
                elements.push(MenuElement::Rect {
                    x: rect[0],
                    y: rect[1],
                    w: rect[2],
                    h: rect[3],
                    corner_radius: 0.0,
                    color: COL_ROW_HOVER,
                });
            }
            let me = player.uuid == self.social_ui.own;
            let hidden = social::is_hidden(&player.uuid);
            let online = self.social_ui.players.iter().any(|p| p.uuid == player.uuid);

            elements.push(MenuElement::SkinFace {
                x: row_x + px(layout::PAD),
                y: y + (item_h - px(FACE)) / 2.0,
                size: px(FACE),
                uuid: player.uuid.to_string(),
                tint: WHITE,
            });
            let btn_w = px(TOGGLE_W);
            let text_x = px(layout::PAD * 2.0 + FACE + 2.0) + row_x;
            let text_w = if me {
                row_x + row_w - text_x - px(layout::PAD)
            } else {
                row_x + row_w - btn_w - px(layout::PAD * 2.0) - text_x
            };
            let name_y = y + px(6.0);
            elements.push(MenuElement::Text {
                x: text_x,
                y: name_y,
                text: layout::ellipsize(&player.name, text_w.max(0.0), &wf),
                scale: fs,
                color: WHITE,
                centered: false,
            });
            // `gui.socialInteractions.status_*`.
            let status = match (hidden, online, me) {
                (_, _, true) => "You",
                (true, true, _) => "Hidden",
                (true, false, _) => "Hidden - Offline",
                (false, true, _) => "",
                (false, false, _) => "Offline",
            };
            if !status.is_empty() {
                elements.push(MenuElement::Text {
                    x: text_x,
                    y: name_y + px(11.0),
                    text: status.into(),
                    scale: fs,
                    color: COL_NOTE,
                    centered: false,
                });
            }
            // You cannot hide yourself.
            if !me {
                let label = if hidden { "Show" } else { "Hide" };
                let (bx, by) = (
                    row_x + row_w - btn_w - px(layout::PAD),
                    y + (item_h - px(TOGGLE_H)) / 2.0,
                );
                let on = common::push_button(
                    elements,
                    cursor,
                    bx,
                    by,
                    btn_w,
                    px(TOGGLE_H),
                    gs,
                    fs,
                    label,
                    true,
                );
                *any_hovered |= on;
                #[cfg(feature = "test-harness")]
                crate::harness::buttons::note(
                    &format!("{label} {}", player.name),
                    [bx, by, btn_w, px(TOGGLE_H)],
                );
                if on && clicked {
                    toggled = Some(player.clone());
                }
            }
            y += item_h;
        }
        elements.push(MenuElement::ScissorPop);
        push_scrollbar(
            elements,
            bar_x,
            top,
            h,
            total,
            self.scroll_offset,
            gs,
            px(16.0),
        );
        if let Some(player) = toggled {
            social::toggle(&player);
            // A player just shown leaves the Hidden tab at once.
            if on_hidden_tab {
                self.glide.clear();
            }
        }
    }
}

/// What an empty tab says: the line, and a hint under it.
fn empty_lines(tab: SocialTab, searching: bool) -> (&'static str, Option<&'static str>) {
    if searching {
        return ("Couldn't find any players with that name", None);
    }
    match tab {
        SocialTab::All => ("No players online", None),
        SocialTab::Hidden => ("No players hidden in chat", None),
        SocialTab::Blocked => (
            "No blocked players in chat",
            Some("Manage with Microsoft account"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_tabs_say_why() {
        assert_eq!(
            empty_lines(SocialTab::Hidden, false).0,
            "No players hidden in chat"
        );
        assert_eq!(
            empty_lines(SocialTab::Blocked, false).1,
            Some("Manage with Microsoft account")
        );
        // A search that finds nothing says so on every tab.
        for tab in SocialTab::ALL {
            assert_eq!(
                empty_lines(tab, true).0,
                "Couldn't find any players with that name"
            );
        }
    }
}
