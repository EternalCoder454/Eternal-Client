//! Eternal: the Friends screen's Chats tab: direct messages and group chats
//! (`friends::chat`), kept as plain as a chat can be. Three views:
//! the conversation list, one conversation with its message field, and a
//! friend picker for starting a group or adding to one.
//!
//! Wrapped message rows are cached by the store's change counter, the
//! conversation and the width, so an idle chat lays out nothing per frame.

use eternal_friends_proto::{MAX_DM_CHARS, MAX_GROUP_MEMBERS, MAX_GROUP_NAME_CHARS};

use super::*;
use crate::friends::chat::{self, ChatKey, LineState};

const COL_MINE: [f32; 4] = common::rgb(0xB8C8FF);
const COL_UNREAD: [f32; 4] = common::rgb(0xFFFF55);
const BACK_W: f32 = 50.0;
const SEND_W: f32 = 56.0;

/// The Chats tab's own state, inside `FriendsUi`.
pub struct ChatsUi {
    /// The open conversation and its title.
    pub open: Option<(ChatKey, String)>,
    pub message: TextFieldState,
    pub group_name: TextFieldState,
    /// The friend picker, when it is up.
    pub picker: Option<Picker>,
    /// How far the messages are scrolled up from the newest, in px.
    scroll: f32,
    /// Wrapped rows for (generation, chat, width): text, colour, indent and
    /// when the message was sent (Unix ms).
    rows: Option<(u64, ChatKey, u32, Vec<ChatRow>, bool)>,
    /// The generation an older page was last asked at.
    older_asked: u64,
}

/// One wrapped row of a message: text, colour, indent, sent at (Unix ms).
type ChatRow = (String, [f32; 4], f32, u64);

/// Picking friends for a new group, or to add to one.
pub struct Picker {
    /// The group being added to; None starts a new one.
    pub group: Option<String>,
    /// Picked friends' undashed UUIDs.
    pub picked: Vec<String>,
}

impl ChatsUi {
    pub fn new() -> Self {
        Self {
            open: None,
            message: TextFieldState::new(MAX_DM_CHARS),
            group_name: TextFieldState::new(MAX_GROUP_NAME_CHARS),
            picker: None,
            scroll: 0.0,
            rows: None,
            older_asked: u64::MAX,
        }
    }

    pub fn reset(&mut self) {
        self.open = None;
        self.picker = None;
        self.message.clear();
        self.group_name.clear();
        self.scroll = 0.0;
        self.rows = None;
        chat::close();
    }

    /// Eternal: a conversation or the friend picker is up (Esc backs out
    /// of it rather than leaving the Friends screen).
    pub fn is_inside(&self) -> bool {
        self.open.is_some() || self.picker.is_some()
    }

    /// Back one level: the picker closes to what was under it, a
    /// conversation to the list.
    pub fn back(&mut self) {
        if self.picker.is_some() {
            self.picker = None;
            self.group_name.clear();
        } else {
            self.reset();
        }
    }
}

/// "Sent 14:32" today, "Sent Dec 17, 14:32" before, in local time.
fn sent_label(unix_ms: u64) -> String {
    use chrono::{Local, TimeZone};
    let Some(at) = Local.timestamp_millis_opt(unix_ms as i64).single() else {
        return String::new();
    };
    if at.date_naive() == Local::now().date_naive() {
        format!("Sent {}", at.format("%H:%M"))
    } else {
        format!("Sent {}", at.format("%b %-d, %H:%M"))
    }
}

/// Greedy word wrap to `max_w`; a word longer than a row breaks by
/// characters.
pub(super) fn wrap(text: &str, max_w: f32, width: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut rows = Vec::new();
    let mut row = String::new();
    for word in text.split(' ') {
        let candidate = if row.is_empty() {
            word.to_owned()
        } else {
            format!("{row} {word}")
        };
        if width(&candidate) <= max_w {
            row = candidate;
            continue;
        }
        if !row.is_empty() {
            rows.push(std::mem::take(&mut row));
        }
        for c in word.chars() {
            row.push(c);
            if width(&row) > max_w && row.chars().count() > 1 {
                row.pop();
                rows.push(std::mem::take(&mut row));
                row.push(c);
            }
        }
    }
    if !row.is_empty() || rows.is_empty() {
        rows.push(row);
    }
    rows
}

impl MainMenu {
    /// Opens a conversation from anywhere on the screen.
    pub(super) fn open_chat(&mut self, key: ChatKey, name: String) {
        if self.friend_tab != FriendTab::Chats {
            self.select_friend_tab(FriendTab::Chats);
        }
        chat::open(&key, &name);
        let ui = &mut self.friends_ui.chats;
        ui.open = Some((key, name));
        ui.picker = None;
        ui.scroll = 0.0;
        ui.message.clear();
        self.focused_field = Some(2);
        self.friends_ui.chats.message.set_focused(true);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn chats_tab(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        ctx: &mut FocusCtx,
        input: &MenuInput,
        f: &Frame,
        lists: &FriendLists,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        if self.friends_ui.chats.picker.is_some() {
            self.chat_picker(elements, any_hovered, ctx, input, f, lists, text_width_fn);
        } else if let Some((key, name)) = self.friends_ui.chats.open.clone() {
            self.chat_view(
                elements,
                any_hovered,
                ctx,
                input,
                f,
                &key,
                &name,
                text_width_fn,
            );
        } else {
            self.chat_list(elements, any_hovered, ctx, input, f, text_width_fn);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn chat_list(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        ctx: &mut FocusCtx,
        input: &MenuInput,
        f: &Frame,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let list = chat::conversations();
        if list.is_empty() {
            if self.friends_message(
                elements,
                any_hovered,
                ctx,
                input,
                f,
                false,
                &[
                    ("No chats yet", WHITE),
                    (
                        "Message a friend from their row in the Friends tab,",
                        COL_NOTE,
                    ),
                    ("or start a group chat.", COL_NOTE),
                ],
                Some("New Group"),
            ) {
                self.open_picker(None);
            }
            return;
        }
        let gs = f.gs;
        let (list_x, list_w) = layout::list_column(f.gui_w);
        let btn_h = common::BTN_H * gs;
        let top_y = f.content_top + f.px(FIELD_GAP);
        if push_button_f(
            elements,
            ctx,
            any_hovered,
            input.cursor,
            input.clicked,
            f.px(list_x + list_w - 80.0),
            top_y,
            f.px(80.0),
            btn_h,
            gs,
            "New Group",
            true,
        ) {
            self.open_picker(None);
        }
        let top = self.push_action_error(elements, f, top_y + btn_h + f.px(FIELD_GAP));
        let bottom = f.content_bottom;
        let row_h = f.px(ROW_H);
        let total = row_h * list.len() as f32;
        let in_list = common::hit_test(input.cursor, [0.0, top, f.screen_w, bottom - top]);
        self.glide_list(
            in_list,
            -input.scroll_delta * row_h / 2.0,
            (total - (bottom - top)).max(0.0),
        );
        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: top,
            w: f.screen_w,
            h: bottom - top,
        });
        let (row_x, row_w) = (f.px(list_x), f.px(list_w));
        let wf = |s: &str| text_width_fn(s, f.fs);
        let mut clicked = None;
        let mut y = top - self.scroll_offset;
        for s in &list {
            if y + row_h > top && y < bottom {
                let rect = [row_x, y, row_w, row_h];
                let hovered = in_list && common::hit_test(input.cursor, rect);
                if hovered {
                    elements.push(MenuElement::Rect {
                        x: rect[0],
                        y: rect[1],
                        w: rect[2],
                        h: rect[3],
                        corner_radius: 0.0,
                        color: COL_ROW_HOVER,
                    });
                    *any_hovered = true;
                    if input.clicked {
                        clicked = Some((s.key.clone(), s.name.clone()));
                    }
                }
                #[cfg(feature = "test-harness")]
                crate::ui::harness_buttons::note(&format!("Chat {}", s.name), rect);
                let title = match s.key {
                    ChatKey::Group(_) => format!("{} ({})", s.name, s.members),
                    ChatKey::Direct(_) => s.name.clone(),
                };
                // Eternal: laid out as the Friends tab's rows: a face for
                // a friend (a group's members' first faces would crowd it),
                // the unread count at the right edge.
                let face = f.px(FACE);
                if let ChatKey::Direct(uuid) = &s.key {
                    elements.push(MenuElement::SkinFace {
                        x: row_x + f.px(layout::PAD),
                        y: y + (row_h - face) / 2.0,
                        size: face,
                        uuid: uuid.clone(),
                        tint: WHITE,
                    });
                }
                let text_x = row_x + f.px(layout::PAD) * 2.0 + face;
                let unread = (s.unread > 0).then(|| format!("{} new", s.unread));
                let unread_w = unread.as_deref().map_or(0.0, |u| wf(u) + f.px(8.0));
                let text_w = row_x + row_w - text_x - f.px(layout::PAD);
                let line_y = y + (row_h - f.fs * 2.0 - f.px(2.0)) / 2.0;
                elements.push(MenuElement::Text {
                    x: text_x,
                    y: line_y,
                    text: layout::ellipsize(&title, text_w - unread_w, &wf),
                    scale: f.fs,
                    color: WHITE,
                    centered: false,
                });
                if let Some(unread) = unread {
                    elements.push(MenuElement::Text {
                        x: row_x + row_w - f.px(layout::PAD) - wf(&unread),
                        y: line_y,
                        text: unread,
                        scale: f.fs,
                        color: COL_UNREAD,
                        centered: false,
                    });
                }
                if let Some(last) = &s.last {
                    elements.push(MenuElement::Text {
                        x: text_x,
                        y: line_y + f.fs + f.px(2.0),
                        text: layout::ellipsize(last, text_w, &wf),
                        scale: f.fs,
                        color: COL_NOTE,
                        centered: false,
                    });
                }
            }
            y += row_h;
        }
        elements.push(MenuElement::ScissorPop);
        if let Some((key, name)) = clicked {
            self.open_chat(key, name);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn chat_view(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        ctx: &mut FocusCtx,
        input: &MenuInput,
        f: &Frame,
        key: &ChatKey,
        name: &str,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let gs = f.gs;
        let (list_x, list_w) = layout::list_column(f.gui_w);
        let btn_h = common::BTN_H * gs;
        let head_y = f.content_top + f.px(FIELD_GAP);
        if push_button_f(
            elements,
            ctx,
            any_hovered,
            input.cursor,
            input.clicked,
            f.px(list_x),
            head_y,
            f.px(BACK_W),
            btn_h,
            gs,
            "Back",
            true,
        ) {
            self.friends_ui.chats.reset();
            self.unfocus_current_field();
            self.focused_field = None;
            return;
        }
        let group = match key {
            ChatKey::Group(id) => Some(id.clone()),
            ChatKey::Direct(_) => None,
        };
        let members = group.as_deref().and_then(chat::group_members);
        let count = members.as_ref().map_or(0, |(m, _)| m.len());
        let title = match &group {
            Some(_) => format!("{name} ({count}/{MAX_GROUP_MEMBERS})"),
            None => name.to_owned(),
        };
        // Eternal: the title sits between Back and the group's buttons,
        // shortened to fit rather than running under them.
        let gap_left = list_x + BACK_W + 4.0;
        let gap_right = list_x + list_w
            - if group.is_some() {
                BACK_W * 2.0 + 8.0
            } else {
                0.0
            };
        let gap_w = (gap_right - gap_left).max(8.0);
        let title = layout::ellipsize(&title, f.px(gap_w - 4.0), &|s| text_width_fn(s, f.fs));
        let title_w = text_width_fn(&title, f.fs);
        let title_x = f.px(gap_left + gap_w / 2.0);
        elements.push(MenuElement::Text {
            x: title_x,
            y: head_y + (btn_h - f.fs) / 2.0,
            text: title,
            scale: f.fs,
            color: WHITE,
            centered: true,
        });
        // Hovering a group's title lists who is in it.
        if let Some((list, _)) = &members
            && common::hit_test(
                input.cursor,
                [title_x - title_w / 2.0, head_y, title_w, btn_h],
            )
        {
            let names: Vec<String> = list.iter().map(|(_, n)| n.clone()).collect();
            common::push_tooltip(
                elements,
                input.cursor,
                f.screen_w,
                f.screen_h,
                gs,
                &names.join(", "),
            );
        }
        if let Some(id) = &group {
            let right = list_x + list_w;
            if push_button_f(
                elements,
                ctx,
                any_hovered,
                input.cursor,
                input.clicked,
                f.px(right - BACK_W),
                head_y,
                f.px(BACK_W),
                btn_h,
                gs,
                "Leave",
                true,
            ) {
                // Asked first, on vanilla's confirm screen.
                self.friends_ui.pending_leave = Some((id.clone(), name.to_owned()));
                return;
            }
            if push_button_f(
                elements,
                ctx,
                any_hovered,
                input.cursor,
                input.clicked,
                f.px(right - BACK_W * 2.0 - 4.0),
                head_y,
                f.px(BACK_W),
                btn_h,
                gs,
                "Add",
                count < MAX_GROUP_MEMBERS,
            ) {
                self.open_picker(Some(id.clone()));
                return;
            }
            if count >= MAX_GROUP_MEMBERS {
                let add = [
                    f.px(right - BACK_W * 2.0 - 4.0),
                    head_y,
                    f.px(BACK_W),
                    btn_h,
                ];
                if common::hit_test(input.cursor, add) {
                    common::push_tooltip(
                        elements,
                        input.cursor,
                        f.screen_w,
                        f.screen_h,
                        gs,
                        &format!("The group is full ({MAX_GROUP_MEMBERS} players)"),
                    );
                }
            }
        }

        let field_h = f.px(FIELD_H);
        let field_y = f.content_bottom - field_h - f.px(FIELD_GAP);
        let top = self.push_action_error(elements, f, head_y + btn_h + f.px(FIELD_GAP));
        let bottom = field_y - f.px(FIELD_GAP);
        let (area_x, area_w) = (f.px(list_x), f.px(list_w));
        let line_h = f.fs + f.px(2.0);

        // Rows, re-wrapped only when the chat changed or the width did.
        let generation = chat::generation();
        let width_key = area_w as u32;
        let stale = self
            .friends_ui
            .chats
            .rows
            .as_ref()
            .is_none_or(|(g, k, w, ..)| *g != generation || k != key || *w != width_key);
        if stale {
            let wf = |s: &str| text_width_fn(s, f.fs);
            let (rows, more) = chat::with_lines(key, |lines, more| {
                let mut rows = Vec::new();
                for l in lines {
                    let (color, suffix) = match l.state {
                        LineState::Sent if l.mine => (COL_MINE, ""),
                        LineState::Sent => (WHITE, ""),
                        LineState::Sending => (COL_NOTE, ""),
                        LineState::Failed => (COL_ERROR, " (not sent)"),
                    };
                    // Eternal: lines after the first sit under the message,
                    // not under the name, as a chat app's do.
                    let prefix = format!("{}: ", l.from_name);
                    let indent = wf(&prefix).min(area_w / 3.0);
                    let text = format!("{prefix}{}{suffix}", l.text);
                    let full = area_w - f.px(8.0);
                    let first = wrap(&text, full, &wf);
                    let Some((head, _)) = first.split_first() else {
                        continue;
                    };
                    // `wrap` may fold runs of spaces; then no indent.
                    if !text.starts_with(head.as_str()) {
                        rows.extend(first.into_iter().map(|r| (r, color, 0.0, l.sent_at)));
                        continue;
                    }
                    rows.push((head.clone(), color, 0.0, l.sent_at));
                    let rest = text[head.len()..].trim_start();
                    if !rest.is_empty() {
                        for row in wrap(rest, full - indent, &wf) {
                            rows.push((row, color, indent, l.sent_at));
                        }
                    }
                }
                (rows, more)
            });
            // Eternal: scrolled up reading, new messages at the bottom
            // don't move what's on screen.
            let ui = &mut self.friends_ui.chats;
            if ui.scroll > 0.0
                && let Some((_, old_key, old_w, old_rows, _)) = &ui.rows
                && old_key == key
                && *old_w == width_key
                && let Some(last) = old_rows.last()
                && let Some(at) = rows.iter().rposition(|r| r == last)
            {
                ui.scroll += (rows.len() - 1 - at) as f32 * line_h;
            }
            ui.rows = Some((generation, key.clone(), width_key, rows, more));
        }
        let ui = &mut self.friends_ui.chats;
        let Some((_, _, _, rows, more)) = &ui.rows else {
            return;
        };
        let area_h = bottom - top;
        let total = rows.len() as f32 * line_h;
        let max_scroll = (total - area_h).max(0.0);
        let more = *more;
        let mut scroll = ui.scroll;
        if common::hit_test(input.cursor, [area_x, top, area_w, area_h]) {
            scroll += input.scroll_delta * line_h * 3.0;
        }
        scroll = scroll.clamp(0.0, max_scroll);
        // At the top with older messages left: fetch the page before.
        let fetch_older = more && scroll >= max_scroll && ui.older_asked != generation;
        if fetch_older {
            chat::load_older(key);
        }
        if rows.is_empty() {
            elements.push(MenuElement::Text {
                x: common::gui_half_width(f.screen_w, gs),
                y: top + area_h / 2.0 - f.fs / 2.0,
                text: format!("Say hi to {name}"),
                scale: f.fs,
                color: COL_NOTE,
                centered: true,
            });
        }
        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: top,
            w: f.screen_w,
            h: area_h,
        });
        // Newest at the bottom; scrolling up moves the rows down.
        let mut y = bottom - total + scroll;
        let mut hovered_at = None;
        let mut hovered_failed = false;
        for (row, color, indent, sent_at) in rows {
            if y + line_h > top && y < bottom {
                if common::hit_test(input.cursor, [area_x, y, area_w, line_h])
                    && input.cursor.1 >= top
                    && input.cursor.1 < bottom
                {
                    hovered_at = Some(*sent_at);
                    hovered_failed = *color == COL_ERROR;
                }
                elements.push(MenuElement::Text {
                    x: area_x + f.px(4.0) + indent,
                    y,
                    text: row.clone(),
                    scale: f.fs,
                    color: *color,
                    centered: false,
                });
            }
            y += line_h;
        }
        elements.push(MenuElement::ScissorPop);
        // Eternal: when a message was sent, on hover; one that failed is
        // sent again on a click.
        if let Some(at) = hovered_at.filter(|at| *at > 0) {
            let label = if hovered_failed {
                "Not sent: click to send again".to_owned()
            } else {
                sent_label(at)
            };
            common::push_tooltip(elements, input.cursor, f.screen_w, f.screen_h, gs, &label);
            if hovered_failed && input.clicked {
                *self.action_error.write() = chat::resend(key, name, at).err();
            }
        }
        let ui = &mut self.friends_ui.chats;
        ui.scroll = scroll;
        if fetch_older {
            ui.older_asked = generation;
        }

        // The message field and Send.
        let field_w = list_w - SEND_W - 4.0;
        self.text_field(
            elements,
            TextTarget::ChatMessage,
            2,
            input,
            f.px(list_x),
            field_y,
            f.px(field_w),
            field_h,
            f.fs,
            gs,
            text_width_fn,
        );
        push_field_hint(
            elements,
            &self.friends_ui.chats.message,
            self.focused_field == Some(2),
            f.px(list_x),
            field_y,
            field_h,
            f.fs,
            gs,
            &format!("Message {name}"),
        );
        #[cfg(feature = "test-harness")]
        crate::ui::harness_buttons::note(
            "Chat message",
            [f.px(list_x), field_y, f.px(field_w), field_h],
        );
        let text = self.friends_ui.chats.message.value().to_owned();
        let send = push_button_f(
            elements,
            ctx,
            any_hovered,
            input.cursor,
            input.clicked,
            f.px(list_x + field_w + 4.0),
            field_y,
            f.px(SEND_W),
            field_h,
            gs,
            "Send",
            !text.trim().is_empty(),
        );
        if (send || (self.focused_field == Some(2) && input.enter)) && !text.trim().is_empty() {
            match chat::send_message(key, name, &text) {
                Ok(()) => {
                    self.friends_ui.chats.message.clear();
                    self.friends_ui.chats.scroll = 0.0;
                    *self.action_error.write() = None;
                }
                Err(e) => *self.action_error.write() = Some(e),
            }
        }
    }

    fn open_picker(&mut self, group: Option<String>) {
        let ui = &mut self.friends_ui.chats;
        ui.picker = Some(Picker {
            group: group.clone(),
            picked: Vec::new(),
        });
        ui.group_name.clear();
        self.scroll_offset = 0.0;
        *self.action_error.write() = None;
        self.unfocus_current_field();
        self.focused_field = None;
        if group.is_none() {
            self.focused_field = Some(3);
            self.friends_ui.chats.group_name.set_focused(true);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn chat_picker(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        ctx: &mut FocusCtx,
        input: &MenuInput,
        f: &Frame,
        lists: &FriendLists,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let gs = f.gs;
        let (list_x, list_w) = layout::list_column(f.gui_w);
        let btn_h = common::BTN_H * gs;
        let field_h = f.px(FIELD_H);
        let mut y = f.content_top + f.px(FIELD_GAP);
        let adding = self
            .friends_ui
            .chats
            .picker
            .as_ref()
            .and_then(|p| p.group.clone());
        let members: Vec<String> = adding
            .as_deref()
            .and_then(chat::group_members)
            .map(|(m, _)| m.into_iter().map(|(u, _)| u).collect())
            .unwrap_or_default();
        // Room left, counting us when starting a group.
        let room =
            MAX_GROUP_MEMBERS.saturating_sub(if adding.is_some() { members.len() } else { 1 });
        if adding.is_none() {
            self.text_field(
                elements,
                TextTarget::GroupName,
                3,
                input,
                f.px(list_x),
                y,
                f.px(list_w),
                field_h,
                f.fs,
                gs,
                text_width_fn,
            );
            push_field_hint(
                elements,
                &self.friends_ui.chats.group_name,
                self.focused_field == Some(3),
                f.px(list_x),
                y,
                field_h,
                f.fs,
                gs,
                "Group name",
            );
            #[cfg(feature = "test-harness")]
            crate::ui::harness_buttons::note(
                "Group name",
                [f.px(list_x), y, f.px(list_w), field_h],
            );
            y += field_h + f.px(FIELD_GAP);
        }
        let picked = self
            .friends_ui
            .chats
            .picker
            .as_ref()
            .map_or(0, |p| p.picked.len());
        elements.push(MenuElement::Text {
            x: f.px(list_x),
            y,
            text: format!("Pick friends ({picked}/{room})"),
            scale: f.fs,
            color: COL_NOTE,
            centered: false,
        });
        y += f.fs + f.px(4.0);
        let top = self.push_action_error(elements, f, y);
        let buttons_y = f.content_bottom - btn_h - f.px(FIELD_GAP);
        let bottom = buttons_y - f.px(FIELD_GAP);
        let row_h = f.fs + f.px(8.0);
        let choices: Vec<&FriendView> = lists
            .friends
            .iter()
            .filter(|p| !members.contains(&p.uuid))
            .collect();
        let total = row_h * choices.len() as f32;
        let in_list = common::hit_test(input.cursor, [0.0, top, f.screen_w, bottom - top]);
        self.glide_list(
            in_list,
            -input.scroll_delta * row_h,
            (total - (bottom - top)).max(0.0),
        );
        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: top,
            w: f.screen_w,
            h: bottom - top,
        });
        let mut toggle = None;
        let mut ry = top - self.scroll_offset;
        for p in &choices {
            if ry + row_h > top && ry < bottom {
                let rect = [f.px(list_x), ry, f.px(list_w), row_h];
                let on = self
                    .friends_ui
                    .chats
                    .picker
                    .as_ref()
                    .is_some_and(|pk| pk.picked.contains(&p.uuid));
                let hovered = in_list && common::hit_test(input.cursor, rect);
                if hovered {
                    elements.push(MenuElement::Rect {
                        x: rect[0],
                        y: rect[1],
                        w: rect[2],
                        h: rect[3],
                        corner_radius: 0.0,
                        color: COL_ROW_HOVER,
                    });
                    *any_hovered = true;
                    if input.clicked {
                        toggle = Some(p.uuid.clone());
                    }
                }
                #[cfg(feature = "test-harness")]
                crate::ui::harness_buttons::note(&format!("Pick {}", p.name), rect);
                elements.push(MenuElement::Text {
                    x: rect[0] + f.px(6.0),
                    y: ry + f.px(4.0),
                    text: format!("{} {}", if on { "[x]" } else { "[ ]" }, p.name),
                    scale: f.fs,
                    color: if on { WHITE } else { COL_NOTE },
                    centered: false,
                });
            }
            ry += row_h;
        }
        elements.push(MenuElement::ScissorPop);
        if choices.is_empty() {
            elements.push(MenuElement::Text {
                x: common::gui_half_width(f.screen_w, gs),
                y: top + f.px(8.0),
                text: if adding.is_some() {
                    "All your friends are already in this group".into()
                } else {
                    "Add friends first to start a group".into()
                },
                scale: f.fs,
                color: COL_NOTE,
                centered: true,
            });
        }
        if let Some(uuid) = toggle
            && let Some(pk) = self.friends_ui.chats.picker.as_mut()
        {
            if let Some(i) = pk.picked.iter().position(|u| *u == uuid) {
                pk.picked.remove(i);
            } else if pk.picked.len() < room {
                pk.picked.push(uuid);
            } else {
                self.friends_error(format!("A group takes {MAX_GROUP_MEMBERS} players at most"));
            }
        }

        if !(picked > 0
            && (adding.is_some() || !self.friends_ui.chats.group_name.value().trim().is_empty()))
            && !choices.is_empty()
        {
            elements.push(MenuElement::Text {
                x: common::gui_half_width(f.screen_w, gs),
                y: buttons_y - f.fs - f.px(4.0),
                text: if adding.is_some() {
                    "Pick at least one friend".into()
                } else {
                    "Name the group and pick at least one friend".into()
                },
                scale: f.fs,
                color: COL_NOTE,
                centered: true,
            });
        }
        let half = (list_w - 4.0) / 2.0;
        let label = if adding.is_some() {
            "Add"
        } else {
            "Create Group"
        };
        let ready = picked > 0
            && (adding.is_some() || !self.friends_ui.chats.group_name.value().trim().is_empty());
        if push_button_f(
            elements,
            ctx,
            any_hovered,
            input.cursor,
            input.clicked,
            f.px(list_x),
            buttons_y,
            f.px(half),
            btn_h,
            gs,
            label,
            ready,
        ) || (ready && input.enter && self.focused_field == Some(3))
        {
            let picked = self
                .friends_ui
                .chats
                .picker
                .as_ref()
                .map(|p| p.picked.clone())
                .unwrap_or_default();
            let result = match &adding {
                Some(id) => picked.iter().try_for_each(|u| chat::add_to_group(id, u)),
                None => chat::create_group(self.friends_ui.chats.group_name.value(), &picked),
            };
            match result {
                Ok(()) => {
                    self.friends_ui.chats.picker = None;
                    self.unfocus_current_field();
                    self.focused_field = None;
                    let n = picked.len();
                    self.friends_note(match &adding {
                        Some(_) if n == 1 => "Added 1 friend to the group".into(),
                        Some(_) => format!("Added {n} friends to the group"),
                        None => format!(
                            "Created \"{}\"",
                            self.friends_ui.chats.group_name.value().trim()
                        ),
                    });
                    self.friends_ui.chats.group_name.clear();
                }
                Err(e) => self.friends_error(e),
            }
        }
        if push_button_f(
            elements,
            ctx,
            any_hovered,
            input.cursor,
            input.clicked,
            f.px(list_x + half + 4.0),
            buttons_y,
            f.px(half),
            btn_h,
            gs,
            "Cancel",
            true,
        ) {
            self.friends_ui.chats.picker = None;
            self.unfocus_current_field();
            self.focused_field = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn messages_wrap_by_word_and_long_words_by_character() {
        let width = |s: &str| s.chars().count() as f32;
        assert_eq!(
            wrap("hello there friend", 11.0, &width),
            ["hello there", "friend"]
        );
        assert_eq!(wrap("abcdefghij", 4.0, &width), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 4.0, &width), [""]);
    }
}
