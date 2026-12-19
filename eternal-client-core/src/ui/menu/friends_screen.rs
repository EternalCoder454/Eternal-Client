//! The Friends screen, opened from the title screen's Friends button.
//!
//! Eternal: reworked from Pomme's port of vanilla's friends overlay, whose
//! tab and remove sprites 26.4 no longer ships, into a vanilla
//! header/footer screen: the title over Friends / Requests / Add Friend tabs,
//! the list in the dimmed panel between the separators, and Refresh and
//! Done in the footer. Rows show their actions as small widget buttons on
//! hover; removing a friend asks first, on vanilla's confirm screen. The
//! layout is in `friends_layout`.

use super::friends_layout::{self as layout, ACTION, FACE, FIELD_GAP, FIELD_H, ROW_H};
use super::*;
use crate::ui::friends::{FriendLists, FriendStatus, FriendView, FriendsState};

/// `ChatFormatting.GREEN`, for anyone online and for a request that went
/// through.
const COL_ONLINE: [f32; 4] = common::rgb(0x55FF55);
/// Vanilla's offline presence grey (-6250336).
const COL_OFFLINE: [f32; 4] = common::LIGHT_GRAY;
/// Secondary lines: `ChatFormatting.GRAY`.
const COL_NOTE: [f32; 4] = common::rgb(0xAAAAAA);
/// `ChatFormatting.RED`, for the friends service's errors.
const COL_ERROR: [f32; 4] = common::rgb(0xFF5555);
/// A hovered row's wash, as the server and world lists draw it.
const COL_ROW_HOVER: [f32; 4] = [1.0, 1.0, 1.0, 0.04];
/// The status dot's size, in GUI px.
const DOT: f32 = 4.0;
/// The list's padding above the first row and below the last.
const LIST_PAD: f32 = 4.0;
/// A Requests section's header line.
const SECTION_H: f32 = 16.0;
const MESSAGE_BTN_W: f32 = 120.0;

/// Eternal: the Friends screen's own state, beside the menu's.
mod chats;

pub struct FriendsUi {
    /// The Friends tab's search field.
    pub search: TextFieldState,
    /// Eternal: the Chats tab.
    pub chats: chats::ChatsUi,
    /// Who the Add Friend tab last sent a request to, to say how it went.
    sent_to: Option<String>,
    /// Eternal: the last action's outcome when it went well (shown green
    /// where an error shows red).
    note: Option<String>,
    /// Eternal: a group the player asked to leave, waiting on the confirm
    /// screen: its id and name.
    pending_leave: Option<(String, String)>,
    /// Eternal: the friend row last clicked and when, for a double-click
    /// that opens your chat with them (as a server row's double-click joins).
    last_row_click: Option<(String, std::time::Instant)>,
    /// Eternal: the row picked with the arrow keys (by uuid); Enter opens
    /// your chat with them, or accepts their request.
    keyboard_row: Option<String>,
}

impl FriendsUi {
    pub fn new(max_search: usize) -> Self {
        Self {
            search: TextFieldState::new(max_search),
            chats: chats::ChatsUi::new(),
            sent_to: None,
            note: None,
            pending_leave: None,
            last_row_click: None,
            keyboard_row: None,
        }
    }

    /// A fresh visit: no search, nothing sent.
    pub fn reset(&mut self) {
        self.search.clear();
        self.sent_to = None;
        self.note = None;
        self.pending_leave = None;
        self.last_row_click = None;
        self.keyboard_row = None;
        self.chats.reset();
    }
}

/// The frame's sizes, in framebuffer px unless named `gui_*`.
struct Frame {
    gs: f32,
    fs: f32,
    screen_w: f32,
    screen_h: f32,
    gui_w: f32,
    content_top: f32,
    content_bottom: f32,
}

impl Frame {
    fn px(&self, gui: f32) -> f32 {
        gui * self.gs
    }

    /// The top of a block `h` px tall in the panel, a little above centre.
    fn stack_top(&self, h: f32) -> f32 {
        self.px(layout::stack_top(
            layout::CONTENT_TOP,
            (self.content_bottom - self.content_top) / self.gs,
            h / self.gs,
        ))
    }
}

/// What a list row is: a friend, or a request either way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RowKind {
    Friend,
    Incoming,
    Outgoing,
}

/// A line of a scrolling list.
enum Item<'a> {
    Header(String),
    Row(&'a FriendView, RowKind),
}

impl Item<'_> {
    fn height(&self) -> f32 {
        match self {
            Self::Header(_) => SECTION_H,
            Self::Row(..) => ROW_H,
        }
    }
}

/// A row's small widget buttons, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowAction {
    /// Eternal: open a chat with them (`friends::chat`).
    Message,
    /// Eternal: join the world they share (`friends::sharing`).
    Join,
    /// Eternal: invite them to the world we share.
    Invite,
    Remove,
    Accept,
    Decline,
    Cancel,
}

impl RowAction {
    fn of(kind: RowKind) -> &'static [RowAction] {
        match kind {
            RowKind::Friend => &[RowAction::Remove],
            RowKind::Incoming => &[RowAction::Accept, RowAction::Decline],
            RowKind::Outgoing => &[RowAction::Cancel],
        }
    }

    /// Eternal: a friend's row also offers Join when they share a world,
    /// and Invite when we share one and they're online.
    fn for_row(kind: RowKind, person: &FriendView, sharing: bool) -> Vec<RowAction> {
        let mut actions = Vec::new();
        if kind == RowKind::Friend {
            actions.push(RowAction::Message);
            if person.hosting.is_some() {
                actions.push(RowAction::Join);
            } else if sharing && person.status != FriendStatus::Offline {
                actions.push(RowAction::Invite);
            }
        }
        actions.extend_from_slice(Self::of(kind));
        actions
    }

    /// The sprite at its size in GUI px. 26.4 has no `friends/remove`, so
    /// Remove shares Decline's cross.
    fn icon(self) -> IconFace {
        let (id, size) = match self {
            Self::Accept => (SpriteId::FriendsAccept, 18.0),
            Self::Remove | Self::Decline => (SpriteId::FriendsReject, 18.0),
            Self::Cancel => (SpriteId::FriendsCancel, 16.0),
            Self::Message => return IconFace::Glyph(ICON_COMMENT),
            Self::Join => return IconFace::Glyph(ICON_PLAY),
            Self::Invite => return IconFace::Glyph(ICON_ENVELOPE),
        };
        IconFace::Sprite {
            id,
            w: size,
            h: size,
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            Self::Message => "Message",
            Self::Join => "Join Their World",
            Self::Invite => "Invite to Your World",
            Self::Remove => "Remove Friend",
            Self::Accept => "Accept Request",
            Self::Decline => "Decline Request",
            Self::Cancel => "Cancel Request",
        }
    }
}

impl MainMenu {
    pub fn build_friends(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        // Eternal: leaving a group asks first too.
        if let Some((id, name)) = self.friends_ui.pending_leave.clone() {
            let (result, choice) = self.build_confirm(
                screen_w,
                screen_h,
                input,
                text_width_fn,
                &format!("Leave the group \"{name}\"?"),
                "You'll need an invite from a member to join it again.",
                "Leave Group",
            );
            if let Some(leave) = choice {
                self.friends_ui.pending_leave = None;
                self.focus = None;
                if leave {
                    match crate::friends::chat::leave_group(&id) {
                        Ok(()) => self.friends_note(format!("You left \"{name}\"")),
                        Err(e) => self.friends_error(e),
                    }
                    self.friends_ui.chats.reset();
                }
            }
            return result;
        }
        // Removing a friend asks first, on vanilla's confirm screen.
        if let Some((uuid, name)) = self.pending_remove.clone() {
            let (result, choice) = self.build_confirm(
                screen_w,
                screen_h,
                input,
                text_width_fn,
                &format!("Remove {name} from your friends?"),
                "They'll need a new request to be friends again.",
                "Remove",
            );
            if let Some(remove) = choice {
                self.pending_remove = None;
                // The confirm screen's focus ring isn't the list's.
                self.focus = None;
                if remove {
                    self.friend_mutate(FriendOp::Remove(uuid));
                    self.friends_note(format!("Removed {name} from your friends"));
                }
            }
            return result;
        }

        // Eternal: how sharing and joining went, and invites
        // (`friends::sharing`), on the screen's message line.
        for line in crate::friends::sharing::take_notices() {
            if crate::friends::sharing::is_problem(&line) {
                self.friends_error(line);
            } else {
                self.friends_note(line);
            }
        }

        let gs = self.gui_scale(screen_w, screen_h);
        let gui_h = common::gui_size(screen_h, gs);
        let f = Frame {
            gs,
            fs: common::FONT_SIZE * gs,
            screen_w,
            screen_h,
            gui_w: common::gui_size(screen_w, gs),
            content_top: layout::CONTENT_TOP * gs,
            content_bottom: (gui_h - layout::FOOTER_H) * gs,
        };

        // Esc lets go of a focused field first, then backs out of the
        // friend picker or an open chat, then leaves.
        if input.escape {
            let inside = self.friend_tab == FriendTab::Chats && self.friends_ui.chats.is_inside();
            // Eternal: one Esc leaves a conversation even though its
            // message box has the keyboard, as vanilla's chat closes on one.
            if inside {
                self.unfocus_current_field();
                self.focused_field = None;
                self.friends_ui.chats.back();
            } else if self.focused_field.is_some() {
                self.unfocus_current_field();
                self.focused_field = None;
            } else {
                self.set_screen(Screen::Main, key_bindings);
                return empty_result();
            }
        }
        if input.f5 {
            self.refresh_friends_now();
        }

        let state = self.friends_data.read().clone();
        let signed_in = self.access_token.is_some();
        let lists = match &state {
            FriendsState::Loaded(lists) => Some(lists),
            _ => None,
        };

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;
        elements.push(MenuElement::Text {
            x: common::gui_half_width(screen_w, gs),
            y: f.px(layout::TITLE_Y),
            text: "Friends".into(),
            scale: f.fs,
            color: WHITE,
            centered: true,
        });
        push_menu_backdrop(
            &mut elements,
            0.0,
            f.content_top,
            screen_w,
            f.content_bottom - f.content_top,
            gs,
        );
        elements.push(MenuElement::Image {
            x: 0.0,
            y: f.content_bottom,
            w: screen_w,
            h: f.px(SEP_H),
            sprite: SpriteId::FooterSeparator,
            tint: WHITE,
        });
        self.friends_tabs(
            &mut elements,
            &mut any_hovered,
            input,
            &f,
            lists,
            text_width_fn,
        );

        self.focus_advance(input);
        let mut ctx = self.make_focus_ctx(input);
        // Space and Enter type into a focused field rather than pressing a
        // button that kept keyboard focus.
        ctx.activate &= self.focused_field.is_none();

        match (signed_in, &state, self.friend_tab) {
            (false, ..) => {
                if self.friends_message(
                    &mut elements,
                    &mut any_hovered,
                    &mut ctx,
                    input,
                    &f,
                    false,
                    &[
                        ("Sign in to use friends", WHITE),
                        ("Friends need a Microsoft account.", COL_NOTE),
                    ],
                    Some("Sign In"),
                ) {
                    self.open_account(key_bindings);
                }
            }
            (true, _, FriendTab::Add) => {
                self.add_friend_tab(
                    &mut elements,
                    &mut any_hovered,
                    &mut ctx,
                    input,
                    &f,
                    lists,
                    text_width_fn,
                );
            }
            (true, FriendsState::Loaded(lists), FriendTab::Friends) => {
                self.friends_tab(
                    &mut elements,
                    &mut any_hovered,
                    &mut ctx,
                    input,
                    &f,
                    lists,
                    text_width_fn,
                );
            }
            (true, FriendsState::Loaded(lists), FriendTab::Chats) => {
                self.chats_tab(
                    &mut elements,
                    &mut any_hovered,
                    &mut ctx,
                    input,
                    &f,
                    lists,
                    text_width_fn,
                );
            }
            (true, FriendsState::Loaded(lists), FriendTab::Requests) => {
                self.requests_tab(
                    &mut elements,
                    &mut any_hovered,
                    &mut ctx,
                    input,
                    &f,
                    lists,
                    text_width_fn,
                );
            }
            (true, FriendsState::Failed(error), _) => {
                if self.friends_message(
                    &mut elements,
                    &mut any_hovered,
                    &mut ctx,
                    input,
                    &f,
                    false,
                    &[
                        ("Couldn't load your friends", WHITE),
                        (error.as_str(), COL_ERROR),
                    ],
                    Some("Try Again"),
                ) {
                    self.refresh_friends_now();
                }
            }
            (true, FriendsState::Idle | FriendsState::Loading, _) => {
                self.friends_message(
                    &mut elements,
                    &mut any_hovered,
                    &mut ctx,
                    input,
                    &f,
                    false,
                    &[("Loading friends", WHITE), (loading_dots(), COL_NOTE)],
                    None,
                );
            }
        }

        // Footer: Refresh and Done.
        let (pair_x, pair_w) = layout::footer_pair(f.gui_w);
        let btn_h = common::BTN_H * gs;
        let btn_y = f.content_bottom + (f.px(layout::FOOTER_H) - btn_h) / 2.0;
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            input.cursor,
            input.clicked,
            f.px(pair_x),
            btn_y,
            f.px(pair_w),
            btn_h,
            gs,
            "Refresh",
            signed_in,
        ) {
            self.refresh_friends_now();
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            input.cursor,
            input.clicked,
            f.px(pair_x + pair_w + layout::FOOTER_STEP),
            btn_y,
            f.px(pair_w),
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

    /// Vanilla's `TabNavigationBar` under the title, with the header
    /// separator either side of it.
    fn friends_tabs(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        input: &MenuInput,
        f: &Frame,
        lists: Option<&FriendLists>,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let count = |label: &str, n: usize| {
            if n == 0 {
                label.to_owned()
            } else {
                format!("{label} ({n})")
            }
        };
        let tabs = [
            (
                FriendTab::Friends,
                count("Friends", lists.map_or(0, |l| l.friends.len())),
            ),
            (
                FriendTab::Requests,
                count("Requests", lists.map_or(0, |l| l.incoming.len())),
            ),
            (
                FriendTab::Chats,
                count("Chats", crate::friends::chat::unread_total() as usize),
            ),
            (FriendTab::Add, "Add Friend".to_owned()),
        ];
        let (bar_x, tab_w) = layout::tab_bar(f.gui_w, tabs.len());
        let (y, h, w) = (f.px(layout::TABS_Y), f.px(layout::TAB_H), f.px(tab_w));
        for (i, (tab, label)) in tabs.iter().enumerate() {
            let x = f.px(bar_x + tab_w * i as f32);
            let active = self.friend_tab == *tab;
            let hovered = common::hit_test(input.cursor, [x, y, w, h]);
            *any_hovered |= hovered && !active;
            #[cfg(feature = "test-harness")]
            crate::ui::harness_buttons::note(label, [x, y, w, h]);
            let sprite = match (active, hovered) {
                (true, true) => SpriteId::TabSelectedHighlighted,
                (true, false) => SpriteId::TabSelected,
                (false, true) => SpriteId::TabHighlighted,
                (false, false) => SpriteId::Tab,
            };
            nine_slice(elements, x, y, w, h, sprite, f.px(2.0));
            // The selected tab opens onto the panel; the others sit 3 lower.
            let label_top = if active {
                push_menu_backdrop(
                    elements,
                    x + f.px(2.0),
                    y + f.px(2.0),
                    w - f.px(4.0),
                    h - f.px(2.0),
                    f.gs,
                );
                0.0
            } else {
                f.px(3.0)
            };
            elements.push(MenuElement::Text {
                x: x + w / 2.0,
                y: y + label_top + (h - label_top - f.fs) / 2.0,
                text: label.clone(),
                scale: f.fs,
                color: WHITE,
                centered: true,
            });
            if active {
                let uw = text_width_fn(label, f.fs).min(w - f.px(4.0));
                elements.push(MenuElement::Rect {
                    x: x + (w - uw) / 2.0,
                    y: y + h - f.px(2.0),
                    w: uw,
                    h: f.gs,
                    corner_radius: 0.0,
                    color: WHITE,
                });
            }
            if input.clicked && hovered && !active {
                self.select_friend_tab(*tab);
            }
        }
        let start = f.px(bar_x);
        let end = f.px(bar_x + tab_w * tabs.len() as f32);
        for (x, w) in [(0.0, start), (end, f.screen_w - end)] {
            elements.push(MenuElement::Image {
                x,
                y: f.content_top - f.px(SEP_H),
                w,
                h: f.px(SEP_H),
                sprite: SpriteId::HeaderSeparator,
                tint: WHITE,
            });
        }
    }

    fn select_friend_tab(&mut self, tab: FriendTab) {
        if self.friend_tab == FriendTab::Chats && tab != FriendTab::Chats {
            self.friends_ui.chats.reset();
        }
        self.friend_tab = tab;
        self.scroll_offset = 0.0;
        self.glide.clear();
        // Each tab has its own buttons, and the last error was another tab's.
        self.focus = None;
        *self.action_error.write() = None;
        self.friends_ui.note = None;
        self.unfocus_current_field();
        self.focused_field = None;
        // The name field takes the keyboard as the tab opens.
        if tab == FriendTab::Add {
            self.focused_field = Some(0);
            self.add_friend_name.set_focused(true);
        }
    }

    /// Friends tab: a search field over the friends list.
    #[allow(clippy::too_many_arguments)]
    fn friends_tab(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        ctx: &mut FocusCtx,
        input: &MenuInput,
        f: &Frame,
        lists: &FriendLists,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        if lists.friends.is_empty() {
            let illustration = f.content_bottom - f.content_top > f.px(150.0);
            if self.friends_message(
                elements,
                any_hovered,
                ctx,
                input,
                f,
                illustration,
                &[
                    ("No friends yet", WHITE),
                    ("Add one by name in the Add Friend tab.", COL_NOTE),
                ],
                Some("Add Friend"),
            ) {
                self.select_friend_tab(FriendTab::Add);
            }
            return;
        }

        let (list_x, list_w) = layout::list_column(f.gui_w);
        let field = [
            f.px(list_x),
            f.content_top + f.px(FIELD_GAP),
            f.px(list_w),
            f.px(FIELD_H),
        ];
        self.text_field(
            elements,
            TextTarget::FriendSearch,
            1,
            input,
            field[0],
            field[1],
            field[2],
            field[3],
            f.fs,
            f.gs,
            text_width_fn,
        );
        push_field_hint(
            elements,
            &self.friends_ui.search,
            self.focused_field == Some(1),
            field[0],
            field[1],
            field[3],
            f.fs,
            f.gs,
            "Search friends...",
        );
        #[cfg(feature = "test-harness")]
        crate::ui::harness_buttons::note("Search friends...", field);

        let top = self.push_action_error(elements, f, field[1] + field[3] + f.px(FIELD_GAP));
        let shown = layout::filter(&lists.friends, self.friends_ui.search.value());
        if shown.is_empty() {
            elements.push(MenuElement::Text {
                x: common::gui_half_width(f.screen_w, f.gs),
                y: top + f.px(12.0),
                text: "No friends match your search".into(),
                scale: f.fs,
                color: COL_NOTE,
                centered: true,
            });
            return;
        }
        let items: Vec<Item> = shown
            .into_iter()
            .map(|friend| Item::Row(friend, RowKind::Friend))
            .collect();
        self.friend_rows(
            elements,
            any_hovered,
            input,
            f,
            top,
            &items,
            None,
            text_width_fn,
        );
    }

    /// Requests tab: received requests, then sent ones.
    #[allow(clippy::too_many_arguments)]
    fn requests_tab(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        ctx: &mut FocusCtx,
        input: &MenuInput,
        f: &Frame,
        lists: &FriendLists,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let top = self.push_action_error(elements, f, f.content_top + f.px(FIELD_GAP));
        if lists.incoming.is_empty() && lists.outgoing.is_empty() {
            self.friends_message(
                elements,
                any_hovered,
                ctx,
                input,
                f,
                false,
                &[
                    ("No pending requests", WHITE),
                    ("Requests you send or receive show up here.", COL_NOTE),
                ],
                None,
            );
            return;
        }
        let mut items = Vec::new();
        for (list, kind, title) in [
            (&lists.incoming, RowKind::Incoming, "Received"),
            (&lists.outgoing, RowKind::Outgoing, "Sent"),
        ] {
            if !list.is_empty() {
                items.push(Item::Header(format!("{title} ({})", list.len())));
                items.extend(list.iter().map(|request| Item::Row(request, kind)));
            }
        }
        self.friend_rows(
            elements,
            any_hovered,
            input,
            f,
            top,
            &items,
            None,
            text_width_fn,
        );
    }

    /// The scrolling list from `top` to the footer: rows with a face, name
    /// and status, and their actions while hovered. `footer` is a line
    /// after the last row.
    #[allow(clippy::too_many_arguments)]
    fn friend_rows(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        input: &MenuInput,
        f: &Frame,
        top: f32,
        items: &[Item],
        footer: Option<&str>,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let gs = f.gs;
        let cursor = input.cursor;
        let bottom = f.content_bottom;
        let h = bottom - top;
        let (list_x, list_w) = layout::list_column(f.gui_w);
        let (row_x, row_w) = (f.px(list_x), f.px(list_w));
        let footer_h = footer.map_or(0.0, |_| f.px(6.0) + f.fs);
        let total =
            f.px(LIST_PAD * 2.0) + items.iter().map(|i| f.px(i.height())).sum::<f32>() + footer_h;

        let bar_x = f.px(layout::scrollbar_x(f.gui_w, list_x, list_w));
        *any_hovered |= self.drag_scrollbar(input, bar_x, top, h, total, gs, f.px(16.0));
        let in_list = common::hit_test(cursor, [0.0, top, f.screen_w, h]);
        self.glide_list(
            in_list,
            -input.scroll_delta * f.px(ROW_H) / 2.0,
            (total - h).max(0.0),
        );
        let clicked = input.clicked && in_list;
        let sharing = crate::friends::sharing::hosted().is_some();

        // Eternal: Up and Down pick a row, as in vanilla's lists; the list
        // scrolls to keep it in view.
        let steps = input.vertical_steps();
        if steps != 0 {
            let rows: Vec<(&str, f32, f32)> = {
                let mut at = f.px(LIST_PAD);
                let mut out = Vec::new();
                for item in items {
                    let item_h = f.px(item.height());
                    if let Item::Row(person, _) = item {
                        out.push((person.uuid.as_str(), at, item_h));
                    }
                    at += item_h;
                }
                out
            };
            if !rows.is_empty() {
                let now = self
                    .friends_ui
                    .keyboard_row
                    .as_deref()
                    .and_then(|u| rows.iter().position(|(uuid, ..)| *uuid == u));
                let next = match now {
                    Some(i) => (i as i32 + steps).clamp(0, rows.len() as i32 - 1) as usize,
                    None if steps > 0 => 0,
                    None => rows.len() - 1,
                };
                let (uuid, row_top, row_h) = rows[next];
                self.friends_ui.keyboard_row = Some(uuid.to_owned());
                self.glide.clear();
                let max = (total - h).max(0.0);
                if row_top < self.scroll_offset {
                    self.scroll_offset = row_top.clamp(0.0, max);
                } else if row_top + row_h > self.scroll_offset + h {
                    self.scroll_offset = (row_top + row_h - h).clamp(0.0, max);
                }
            }
        }
        let enter = input.enter && self.focused_field.is_none();

        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: top,
            w: f.screen_w,
            h,
        });
        let wf = |s: &str| text_width_fn(s, f.fs);
        let mut tooltip = None;
        let mut act = None;
        let mut y = top + f.px(LIST_PAD) - self.scroll_offset;
        for item in items {
            let item_h = f.px(item.height());
            if y + item_h <= top || y >= bottom {
                y += item_h;
                continue;
            }
            match item {
                Item::Header(title) => push_section_header(elements, &wf, title, y, f),
                Item::Row(person, kind) => {
                    let rect = [row_x, y, row_w, item_h];
                    let hovered = in_list && common::hit_test(cursor, rect);
                    let picked =
                        self.friends_ui.keyboard_row.as_deref() == Some(person.uuid.as_str());
                    if picked {
                        push_outline(elements, rect[0], rect[1], rect[2], rect[3], gs);
                    }
                    if hovered || picked {
                        elements.push(MenuElement::Rect {
                            x: rect[0],
                            y: rect[1],
                            w: rect[2],
                            h: rect[3],
                            corner_radius: 0.0,
                            color: COL_ROW_HOVER,
                        });
                    }
                    #[cfg(feature = "test-harness")]
                    crate::ui::harness_buttons::note(&person.name, rect);
                    let actions = RowAction::for_row(*kind, person, sharing);
                    push_person(elements, f, rect, person, *kind, actions.len(), &wf);
                    if picked
                        && enter
                        && let Some(a) = [RowAction::Message, RowAction::Accept]
                            .into_iter()
                            .find(|a| actions.contains(a))
                    {
                        act = Some((a, *person));
                    }
                    if !hovered {
                        y += item_h;
                        continue;
                    }
                    let size = f.px(ACTION);
                    let by = y + (item_h - size) / 2.0;
                    let mut on_action = false;
                    for (action, ax) in
                        actions
                            .iter()
                            .zip(layout::actions(list_x, list_w, actions.len()))
                    {
                        let bx = f.px(ax);
                        let on = common::hit_test(cursor, [bx, by, size, size]);
                        *any_hovered |= on;
                        on_action |= on;
                        push_icon_widget(elements, bx, by, size, gs, action.icon(), true, on);
                        #[cfg(feature = "test-harness")]
                        crate::ui::harness_buttons::note(
                            &format!("{} {}", action.tooltip(), person.name),
                            [bx, by, size, size],
                        );
                        if on {
                            tooltip = Some(action.tooltip());
                            if clicked {
                                act = Some((*action, *person));
                            }
                        }
                    }
                    // Eternal: double-clicking a friend (off its buttons)
                    // opens your chat with them.
                    if clicked && !on_action && actions.contains(&RowAction::Message) {
                        let now = std::time::Instant::now();
                        let double =
                            self.friends_ui
                                .last_row_click
                                .as_ref()
                                .is_some_and(|(uuid, at)| {
                                    *uuid == person.uuid
                                        && now.duration_since(*at).as_millis()
                                            < super::DOUBLE_CLICK_MS
                                });
                        if double {
                            act = Some((RowAction::Message, *person));
                            self.friends_ui.last_row_click = None;
                        } else {
                            self.friends_ui.last_row_click = Some((person.uuid.clone(), now));
                        }
                    }
                }
            }
            y += item_h;
        }
        if let Some(line) = footer {
            elements.push(MenuElement::Text {
                x: common::gui_half_width(f.screen_w, gs),
                y: y + f.px(6.0),
                text: line.into(),
                scale: f.fs,
                color: COL_NOTE,
                centered: true,
            });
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
            f.px(16.0),
        );
        if let Some(text) = tooltip {
            common::push_tooltip(elements, cursor, f.screen_w, f.screen_h, gs, text);
        }

        if let Some((action, person)) = act {
            let uuid = person.uuid.clone();
            match action {
                RowAction::Remove => self.pending_remove = Some((uuid, person.name.clone())),
                RowAction::Message => {
                    let name = person.name.clone();
                    self.open_chat(crate::friends::chat::ChatKey::Direct(uuid), name);
                }
                RowAction::Join => {
                    let result = match &person.hosting {
                        _ if crate::online::in_world() => {
                            Err("Leave your world first, then join theirs".to_owned())
                        }
                        Some(room) => crate::friends::sharing::join(room.room_id.clone()),
                        None => Err("They stopped sharing their world".to_owned()),
                    };
                    match result {
                        Ok(()) => self.friends_note(format!("Joining {}'s world...", person.name)),
                        Err(e) => self.friends_error(e),
                    }
                }
                RowAction::Invite => match crate::friends::sharing::invite(&uuid) {
                    Ok(()) => self.friends_note(format!("Invited {} to your world", person.name)),
                    Err(e) => self.friends_error(e),
                },
                RowAction::Accept => self.friend_mutate(FriendOp::Accept(uuid)),
                RowAction::Decline => self.friend_mutate(FriendOp::Decline(uuid)),
                RowAction::Cancel => self.friend_mutate(FriendOp::Cancel(uuid)),
            }
        }
    }

    /// Add Friend tab: a name field and Send, how the last request went,
    /// and your own profile name to share.
    #[allow(clippy::too_many_arguments)]
    fn add_friend_tab(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        ctx: &mut FocusCtx,
        input: &MenuInput,
        f: &Frame,
        lists: Option<&FriendLists>,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let gs = f.gs;
        let cx = common::gui_half_width(f.screen_w, gs);
        let col_w = layout::FORM_W.min(f.gui_w - 32.0);
        let col_x = common::gui_centered(f.screen_w, col_w, gs);
        let line = f.fs + f.px(4.0);
        let btn_h = common::BTN_H * gs;
        let field_h = f.px(FIELD_H);
        let stack_h =
            line + field_h + f.px(6.0) + btn_h + f.px(8.0) + line + f.px(14.0) + line * 3.0;
        let mut y = f.stack_top(stack_h);

        elements.push(MenuElement::Text {
            x: col_x,
            y,
            text: "Add a friend by their profile name".into(),
            scale: f.fs,
            color: WHITE,
            centered: false,
        });
        y += line;
        self.text_field(
            elements,
            TextTarget::AddFriend,
            0,
            input,
            col_x,
            y,
            f.px(col_w),
            field_h,
            f.fs,
            gs,
            text_width_fn,
        );
        push_field_hint(
            elements,
            &self.add_friend_name,
            self.focused_field == Some(0),
            col_x,
            y,
            field_h,
            f.fs,
            gs,
            "Enter Profile Name",
        );
        y += field_h + f.px(6.0);

        let name = self.add_friend_name.value().trim().to_owned();
        let send = push_button_f(
            elements,
            ctx,
            any_hovered,
            input.cursor,
            input.clicked,
            col_x,
            y,
            f.px(col_w),
            btn_h,
            gs,
            "Send Friend Request",
            !name.is_empty(),
        );
        // Eternal: the name stays in the field until the request is sent,
        // so a typo can be fixed rather than typed again.
        if (send || (self.focused_field == Some(0) && input.enter)) && !name.is_empty() {
            self.friends_ui.sent_to = Some(name.clone());
            self.friend_mutate(FriendOp::Request(name));
        }
        y += btn_h + f.px(8.0);

        let error = self.action_error.read().clone();
        let note = match (error, &self.friends_ui.sent_to) {
            // Eternal: name the player in words, not as "(name)".
            (Some(error), Some(sent)) if error.starts_with("Unknown player") => {
                Some((format!("No player named \"{sent}\""), COL_ERROR))
            }
            (Some(error), Some(sent)) => Some((format!("{error} (for {sent})"), COL_ERROR)),
            (Some(error), None) => Some((error, COL_ERROR)),
            (None, Some(sent)) => {
                let (text, color) = sent_note(sent, lists);
                if color == COL_ONLINE && self.add_friend_name.value().eq_ignore_ascii_case(sent) {
                    self.add_friend_name.clear();
                }
                Some((text, color))
            }
            (None, None) => None,
        };
        if let Some((text, color)) = note {
            let text = layout::ellipsize(&text, f.px(f.gui_w - 16.0), &|s| text_width_fn(s, f.fs));
            elements.push(MenuElement::Text {
                x: cx,
                y,
                text,
                scale: f.fs,
                color,
                centered: true,
            });
        }
        y += line + f.px(14.0);

        // Your own name, which a click copies (vanilla's profile name
        // button).
        let label = "Your profile name: ";
        let label_w = text_width_fn(label, f.fs);
        let name_w = text_width_fn(&self.username, f.fs);
        let start = cx - ((label_w + name_w) / 2.0 / gs).floor() * gs;
        elements.push(MenuElement::Text {
            x: start,
            y,
            text: label.into(),
            scale: f.fs,
            color: COL_NOTE,
            centered: false,
        });
        elements.push(MenuElement::Text {
            x: start + label_w,
            y,
            text: self.username.clone(),
            scale: f.fs,
            color: WHITE,
            centered: false,
        });
        let name_rect = [start + label_w, y, name_w, f.fs];
        if common::hit_test(input.cursor, name_rect) {
            *any_hovered = true;
            elements.push(MenuElement::Rect {
                x: name_rect[0],
                y: y + f.fs,
                w: name_w,
                h: gs,
                corner_radius: 0.0,
                color: WHITE,
            });
            common::push_tooltip(
                elements,
                input.cursor,
                f.screen_w,
                f.screen_h,
                gs,
                "Copy to clipboard",
            );
            if input.clicked {
                super::servers::write_clipboard(&self.username);
            }
        }
        y += line;
        for text in ["Share it so friends can add you."] {
            if y + f.fs > f.content_bottom - f.px(2.0) {
                break;
            }
            elements.push(MenuElement::Text {
                x: cx,
                y,
                text: text.into(),
                scale: f.fs,
                color: COL_NOTE,
                centered: true,
            });
            y += line;
        }
    }

    /// Eternal: a friend action went well: said in green on the message
    /// line, in place of any error.
    pub(super) fn friends_note(&mut self, text: String) {
        *self.action_error.write() = None;
        self.friends_ui.note = Some(text);
    }

    /// Eternal: a friend action failed: said in red on the message line.
    pub(super) fn friends_error(&mut self, text: String) {
        self.friends_ui.note = None;
        *self.action_error.write() = Some(text);
    }

    /// The last friend action's outcome, an error in red or a note in green,
    /// over the list; returns where the list starts under it.
    fn push_action_error(&self, elements: &mut Vec<MenuElement>, f: &Frame, top: f32) -> f32 {
        let (text, color) = match (self.action_error.read().clone(), &self.friends_ui.note) {
            (Some(error), _) => (error, COL_ERROR),
            (None, Some(note)) => (note.clone(), COL_ONLINE),
            (None, None) => return top,
        };
        elements.push(MenuElement::Text {
            x: common::gui_half_width(f.screen_w, f.gs),
            y: top,
            text,
            scale: f.fs,
            color,
            centered: true,
        });
        top + f.fs + f.px(4.0)
    }

    /// A centred message in the panel, under vanilla's friends illustration
    /// when `illustration` is set and over a button when `button` names one;
    /// returns whether the button was pressed.
    #[allow(clippy::too_many_arguments)]
    fn friends_message(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        ctx: &mut FocusCtx,
        input: &MenuInput,
        f: &Frame,
        illustration: bool,
        lines: &[(&str, [f32; 4])],
        button: Option<&str>,
    ) -> bool {
        const ILLUSTRATION: (f32, f32) = (128.0, 48.0);
        let gs = f.gs;
        let line = f.fs + f.px(4.0);
        let btn_h = common::BTN_H * gs;
        let mut stack_h = line * lines.len() as f32;
        if illustration {
            stack_h += f.px(ILLUSTRATION.1 + 10.0);
        }
        if button.is_some() {
            stack_h += f.px(8.0) + btn_h;
        }
        let mut y = f.stack_top(stack_h);
        let cx = common::gui_half_width(f.screen_w, gs);
        if illustration {
            elements.push(MenuElement::Image {
                x: common::gui_centered(f.screen_w, ILLUSTRATION.0, gs),
                y,
                w: f.px(ILLUSTRATION.0),
                h: f.px(ILLUSTRATION.1),
                sprite: SpriteId::FriendsIllustration,
                tint: WHITE,
            });
            y += f.px(ILLUSTRATION.1 + 10.0);
        }
        for (text, color) in lines {
            elements.push(MenuElement::Text {
                x: cx,
                y,
                text: (*text).into(),
                scale: f.fs,
                color: *color,
                centered: true,
            });
            y += line;
        }
        let Some(label) = button else {
            return false;
        };
        let w = f.px(MESSAGE_BTN_W);
        push_button_f(
            elements,
            ctx,
            any_hovered,
            input.cursor,
            input.clicked,
            cx - w / 2.0,
            y + f.px(8.0),
            w,
            btn_h,
            gs,
            label,
            true,
        )
    }

    /// Apply mouse-wheel scrolling within `area`, clamp the offset, and return
    /// the right-edge gutter to reserve for the scrollbar (0 when it all fits).
    pub fn scroll_region(&mut self, input: &MenuInput, area: [f32; 4], total: f32, gs: f32) -> f32 {
        let max_scroll = (total - area[3]).max(0.0);
        self.glide_list(
            common::hit_test(input.cursor, area),
            -input.scroll_delta * 20.0 * gs,
            max_scroll,
        );
        if max_scroll > 0.0 { 8.0 * gs } else { 0.0 }
    }

    fn friend_mutate(&mut self, op: FriendOp) {
        let Some(friends) = self.friends_provider() else {
            return;
        };
        *self.action_error.write() = None;
        if !matches!(op, FriendOp::Remove(_)) {
            self.friends_ui.note = None;
        }
        match op {
            FriendOp::Request(name) => friends.send_request(name),
            FriendOp::Accept(uuid) => friends.accept_request(uuid),
            FriendOp::Decline(uuid) => friends.decline_request(uuid),
            FriendOp::Cancel(uuid) => friends.cancel_request(uuid),
            FriendOp::Remove(uuid) => friends.remove_friend(uuid),
        }
    }

    /// Re-fetch the friends list + faces (no-op without a signed-in account).
    pub fn refresh_friends_now(&mut self) {
        if let Some(friends) = self.friends_provider() {
            friends.refresh();
        }
    }

    /// Eternal: the selected friends service for the signed-in account.
    pub(super) fn friends_provider(&self) -> Option<Box<dyn crate::friends::FriendsProvider>> {
        crate::friends::provider_for(
            self.friends_backend,
            self.access_token.as_deref(),
            self.player_face
                .as_deref()
                .map(|uuid| (uuid, self.username.as_str())),
            &self.rt,
            &crate::friends::FriendsShared {
                data: std::sync::Arc::clone(&self.friends_data),
                faces: std::sync::Arc::clone(&self.face_cache),
                error: std::sync::Arc::clone(&self.action_error),
            },
        )
    }
}

/// Eternal: what a Friends screen button asks the service to do.
enum FriendOp {
    Request(String),
    Accept(String),
    Decline(String),
    Cancel(String),
    Remove(String),
}

/// Eternal: the in-game tests' made-up friends (`crate::friends::fake_lists`).
#[cfg(feature = "test-harness")]
impl MainMenu {
    /// Signs the menu in to the made-up lists `kind` names, as if a
    /// Microsoft account were signed in, so the title screen's Friends
    /// button opens the screen.
    pub fn set_fake_friends(&mut self, kind: &str) -> Result<(), String> {
        self.access_token = Some(crate::friends::fake_lists::token(kind)?);
        *self.friends_data.write() = crate::friends::fake_lists::state(kind);
        if kind == "populated" {
            crate::friends::chat::seed_fake(&crate::friends::fake_lists::uuid_for);
        }
        Ok(())
    }
}

/// A row's face, name and second line, the text kept clear of `actions`
/// buttons whether or not they show.
fn push_person(
    elements: &mut Vec<MenuElement>,
    f: &Frame,
    rect: [f32; 4],
    person: &FriendView,
    kind: RowKind,
    actions: usize,
    wf: &dyn Fn(&str) -> f32,
) {
    let [x, y, w, h] = rect;
    elements.push(MenuElement::SkinFace {
        x: x + f.px(layout::PAD),
        y: y + (h - f.px(FACE)) / 2.0,
        size: f.px(FACE),
        uuid: person.uuid.clone(),
        tint: WHITE,
    });
    let (text_x, text_w) = layout::row_text(x / f.gs, w / f.gs, actions);
    let (text_x, text_w) = (f.px(text_x), f.px(text_w));
    let name_y = y + f.px(6.0);
    elements.push(MenuElement::Text {
        x: text_x,
        y: name_y,
        text: layout::ellipsize(&person.name, text_w, wf),
        scale: f.fs,
        color: WHITE,
        centered: false,
    });
    let second_y = name_y + f.px(11.0);
    match kind {
        RowKind::Friend => {
            let hosting;
            let (label, color) = match &person.hosting {
                Some(room) => {
                    hosting = format!(
                        "Sharing \"{}\" ({}/{})",
                        room.world_name, room.players, room.max_players
                    );
                    (hosting.as_str(), COL_ONLINE)
                }
                None => status_label(&person.status),
            };
            elements.push(MenuElement::Rect {
                x: text_x,
                y: second_y + f.px(2.0),
                w: f.px(DOT),
                h: f.px(DOT),
                corner_radius: 0.0,
                color,
            });
            let dot_w = f.px(DOT + 3.0);
            elements.push(MenuElement::Text {
                x: text_x + dot_w,
                y: second_y,
                text: layout::ellipsize(label, text_w - dot_w, wf),
                scale: f.fs,
                color,
                centered: false,
            });
        }
        RowKind::Incoming | RowKind::Outgoing => {
            let note = if kind == RowKind::Incoming {
                "Wants to be your friend"
            } else {
                "Waiting for them to accept"
            };
            elements.push(MenuElement::Text {
                x: text_x,
                y: second_y,
                text: layout::ellipsize(note, text_w, wf),
                scale: f.fs,
                color: COL_NOTE,
                centered: false,
            });
        }
    }
}

/// A Requests section's title: white, bold and underlined, centred, as
/// vanilla's RECEIVED and SENT headers.
fn push_section_header(
    elements: &mut Vec<MenuElement>,
    wf: &dyn Fn(&str) -> f32,
    title: &str,
    y: f32,
    f: &Frame,
) {
    let cx = common::gui_half_width(f.screen_w, f.gs);
    let ty = y + f.px(4.0);
    // Faux bold: drawn twice, the second 1px right, as Minecraft's bold is.
    for dx in [0.0, f.gs] {
        elements.push(MenuElement::Text {
            x: cx + dx,
            y: ty,
            text: title.into(),
            scale: f.fs,
            color: WHITE,
            centered: true,
        });
    }
    let tw = wf(title) + f.gs;
    elements.push(MenuElement::Rect {
        x: cx - tw / 2.0,
        y: ty + f.fs + f.gs,
        w: tw,
        h: f.gs,
        corner_radius: 0.0,
        color: WHITE,
    });
}

/// The status line for a friend, and its colour.
fn status_label(status: &FriendStatus) -> (&'static str, [f32; 4]) {
    match status {
        FriendStatus::Online => ("Online", COL_ONLINE),
        FriendStatus::PlayingOffline => ("Online (World)", COL_ONLINE),
        FriendStatus::PlayingServer => ("Online (Server)", COL_ONLINE),
        FriendStatus::PlayingHostedServer => ("Online (LAN)", COL_ONLINE),
        FriendStatus::PlayingRealms => ("Online (Realm)", COL_ONLINE),
        FriendStatus::Offline => ("Offline", COL_OFFLINE),
    }
}

/// How the request to `sent` went, from the lists it changed.
fn sent_note(sent: &str, lists: Option<&FriendLists>) -> (String, [f32; 4]) {
    let has = |list: &[FriendView]| list.iter().any(|f| f.name.eq_ignore_ascii_case(sent));
    match lists {
        Some(lists) if has(&lists.friends) => {
            (format!("You and {sent} are now friends"), COL_ONLINE)
        }
        Some(lists) if has(&lists.outgoing) => {
            (format!("Friend request sent to {sent}"), COL_ONLINE)
        }
        _ => (format!("Sending a friend request to {sent}..."), COL_NOTE),
    }
}

/// The server list's LAN scan dots, for the loading line.
fn loading_dots() -> &'static str {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    match (millis / 300) % 4 {
        0 => "O o o",
        1 => "o O o",
        2 => "o o O",
        _ => "o O o",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(name: &str) -> FriendView {
        FriendView {
            name: name.into(),
            uuid: String::new(),
            status: FriendStatus::Offline,
            hosting: None,
        }
    }

    #[test]
    fn the_add_tab_says_how_a_request_went() {
        let mut lists = FriendLists::default();
        assert_eq!(sent_note("Kai", Some(&lists)).1, COL_NOTE);
        lists.outgoing.push(view("kai"));
        assert_eq!(
            sent_note("Kai", Some(&lists)).0,
            "Friend request sent to Kai"
        );
        lists.friends.push(view("Kai"));
        assert_eq!(
            sent_note("Kai", Some(&lists)).0,
            "You and Kai are now friends"
        );
        assert_eq!(sent_note("Kai", None).1, COL_NOTE);
    }

    #[test]
    fn every_status_has_a_line_and_offline_is_grey() {
        for status in [
            FriendStatus::Online,
            FriendStatus::PlayingOffline,
            FriendStatus::PlayingServer,
            FriendStatus::PlayingHostedServer,
            FriendStatus::PlayingRealms,
        ] {
            assert_eq!(status_label(&status).1, COL_ONLINE);
        }
        assert_eq!(status_label(&FriendStatus::Offline).1, COL_OFFLINE);
    }

    #[test]
    fn friends_sharing_a_world_offer_join_and_others_invite_while_we_share() {
        let mut alex = view("Alex");
        alex.status = FriendStatus::Online;
        assert_eq!(
            RowAction::for_row(RowKind::Friend, &alex, false),
            [RowAction::Message, RowAction::Remove]
        );
        assert_eq!(
            RowAction::for_row(RowKind::Friend, &alex, true),
            [RowAction::Message, RowAction::Invite, RowAction::Remove]
        );
        alex.hosting = Some(crate::ui::friends::HostedRoom {
            room_id: "r".into(),
            world_name: "Survival".into(),
            players: 2,
            max_players: 8,
        });
        assert_eq!(
            RowAction::for_row(RowKind::Friend, &alex, true),
            [RowAction::Message, RowAction::Join, RowAction::Remove]
        );
        // Offline friends can't take an invite.
        let offline = view("Sam");
        assert_eq!(
            RowAction::for_row(RowKind::Friend, &offline, true),
            [RowAction::Message, RowAction::Remove]
        );
        assert_eq!(
            RowAction::for_row(RowKind::Incoming, &alex, true),
            [RowAction::Accept, RowAction::Decline]
        );
    }

    #[test]
    fn rows_offer_their_actions() {
        assert_eq!(RowAction::of(RowKind::Friend), [RowAction::Remove]);
        assert_eq!(
            RowAction::of(RowKind::Incoming),
            [RowAction::Accept, RowAction::Decline]
        );
        assert_eq!(RowAction::of(RowKind::Outgoing), [RowAction::Cancel]);
    }
}
