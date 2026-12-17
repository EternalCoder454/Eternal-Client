//! Eternal: Eternal Friends chat: direct messages with a friend and group
//! chats of up to [`MAX_GROUP_MEMBERS`] players, kept small and simple. The
//! Friends screen's Chats tab reads it; in a world, new messages also come
//! up as chat lines ([`take_notices`]).
//!
//! Direct and group chats share one shape here ([`ChatKey`], [`Line`]); the
//! wire has separate messages for each (`eternal-friends-proto`). The state
//! is global for the same reason as `sharing`'s: the friends connection's
//! task delivers messages and the game's loop and screens read them.
//!
//! Cheap to read every frame: the screen asks [`generation`] and rebuilds
//! its layout only when it changed; each conversation keeps its newest
//! [`KEEP`] lines, and older ones come back a page at a time on request.

use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;

use eternal_friends_proto::{
    ClientMessage, DirectMessage, GroupInfo, GroupMessage, MAX_DM_CHARS, MAX_GROUP_MEMBERS,
    MAX_GROUP_NAME_CHARS, ServerMessage, hyphenate_uuid,
};
use parking_lot::Mutex;

/// Lines a conversation keeps in memory; older ones are fetched again when
/// scrolled to.
pub const KEEP: usize = 200;

/// A conversation: a friend (undashed UUID, as `FriendView::uuid`) or a
/// group chat (its id).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ChatKey {
    Direct(String),
    Group(String),
}

/// One message as the screen shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The server's id; None until the server has it.
    pub id: Option<u64>,
    pub mine: bool,
    pub from_name: String,
    pub text: String,
    /// Unix milliseconds.
    pub sent_at: u64,
    pub state: LineState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineState {
    Sent,
    /// Waiting for the server to confirm it.
    Sending,
    Failed,
}

/// A conversation in the Chats list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub key: ChatKey,
    pub name: String,
    pub unread: u32,
    /// The newest line, as "Name: text".
    pub last: Option<String>,
    pub last_at: u64,
    /// Group members (empty for a direct chat).
    pub members: usize,
}

#[derive(Default)]
struct Conversation {
    name: String,
    lines: VecDeque<Line>,
    /// Older lines remain on the server.
    more: bool,
    /// The newest page was asked for (once per connection).
    history_asked: bool,
    unread: u32,
    /// Group roster and owner (None for a direct chat).
    group: Option<GroupInfo>,
}

impl Conversation {
    fn last_at(&self) -> u64 {
        self.lines.back().map_or(0, |l| l.sent_at)
    }

    fn newest_id(&self) -> Option<u64> {
        self.lines.iter().rev().find_map(|l| l.id)
    }

    fn oldest_id(&self) -> Option<u64> {
        self.lines.iter().find_map(|l| l.id)
    }

    /// Adds a line in id order, skipping one already held.
    fn insert(&mut self, line: Line) {
        if let Some(id) = line.id
            && self.lines.iter().any(|l| l.id == Some(id))
        {
            return;
        }
        let at = match line.id {
            Some(id) => self
                .lines
                .iter()
                .rposition(|l| l.id.is_some_and(|x| x < id))
                .map_or(0, |i| i + 1),
            None => self.lines.len(),
        };
        // Sending lines stay last until confirmed.
        let at = at.min(
            self.lines
                .iter()
                .position(|l| l.state == LineState::Sending)
                .unwrap_or(self.lines.len()),
        );
        self.lines.insert(at, line);
        while self.lines.len() > KEEP {
            self.lines.pop_front();
            self.more = true;
        }
    }
}

#[derive(Default)]
struct State {
    chats: HashMap<ChatKey, Conversation>,
    /// Nonce of each message waiting for the server, and its chat.
    pending: HashMap<u32, ChatKey>,
    next_nonce: u32,
    /// The conversation on screen: its messages count as read.
    open: Option<ChatKey>,
    /// Lines for the game's chat.
    notices: Vec<String>,
    /// Bumped on every change the screen shows.
    generation: u64,
    /// Lists and counts were asked for on this connection.
    synced: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn undashed(uuid: &str) -> String {
    uuid.replace('-', "")
}

fn send(msg: ClientMessage) -> bool {
    super::eternal::send_command(msg)
}

/// What a message may say: trimmed, without control characters or `§`
/// (the server refuses them), at most [`MAX_DM_CHARS`] characters.
pub fn clean(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control() && *c != '§')
        .take(MAX_DM_CHARS)
        .collect()
}

/// The change counter: the screen redraws its message layout only when
/// this moved.
pub fn generation() -> u64 {
    STATE.lock().generation
}

/// Sends `text` to a conversation. The line shows at once, marked sending
/// until the server confirms it.
pub fn send_message(key: &ChatKey, name: &str, text: &str) -> Result<(), String> {
    let text = clean(text);
    if text.is_empty() {
        return Err("Type a message first".into());
    }
    let nonce = {
        let mut s = STATE.lock();
        s.next_nonce = s.next_nonce.wrapping_add(1);
        let nonce = s.next_nonce;
        s.pending.insert(nonce, key.clone());
        let chat = s.chats.entry(key.clone()).or_default();
        if chat.name.is_empty() {
            chat.name = name.to_owned();
        }
        chat.insert(Line {
            id: None,
            mine: true,
            from_name: "You".into(),
            text: text.clone(),
            sent_at: now_ms(),
            state: LineState::Sending,
        });
        s.generation += 1;
        nonce
    };
    let msg = match key {
        ChatKey::Direct(uuid) => ClientMessage::SendDirectMessage {
            to_uuid: hyphenate_uuid(uuid),
            text,
            nonce,
        },
        ChatKey::Group(id) => ClientMessage::SendGroupMessage {
            group_id: id.clone(),
            text,
            nonce,
        },
    };
    if send(msg) {
        Ok(())
    } else {
        fail(nonce);
        Err("Not connected to Eternal Friends".into())
    }
}

fn fail(nonce: u32) {
    let mut s = STATE.lock();
    if let Some(key) = s.pending.remove(&nonce)
        && let Some(chat) = s.chats.get_mut(&key)
        && let Some(line) = chat
            .lines
            .iter_mut()
            .rev()
            .find(|l| l.state == LineState::Sending)
    {
        line.state = LineState::Failed;
        s.generation += 1;
    }
}

/// Opens a conversation on screen: loads its newest page the first time
/// and marks it read.
pub fn open(key: &ChatKey, name: &str) {
    let ask = {
        let mut s = STATE.lock();
        s.open = Some(key.clone());
        let chat = s.chats.entry(key.clone()).or_default();
        if chat.name.is_empty() {
            chat.name = name.to_owned();
        }
        let ask = !chat.history_asked;
        chat.history_asked = true;
        s.generation += 1;
        ask
    };
    if ask {
        send(history_request(key, None));
    }
    mark_read(key);
}

/// The screen left the conversation.
pub fn close() {
    STATE.lock().open = None;
}

/// The conversation on screen, if any.
pub fn opened() -> Option<ChatKey> {
    STATE.lock().open.clone()
}

/// Asks for the page before the oldest line held.
pub fn load_older(key: &ChatKey) {
    let before = {
        let s = STATE.lock();
        match s.chats.get(key) {
            Some(c) if c.more => c.oldest_id(),
            _ => return,
        }
    };
    if before.is_some() {
        send(history_request(key, before));
    }
}

fn history_request(key: &ChatKey, before: Option<u64>) -> ClientMessage {
    match key {
        ChatKey::Direct(uuid) => ClientMessage::RequestDirectHistory {
            with_uuid: hyphenate_uuid(uuid),
            before,
        },
        ChatKey::Group(id) => ClientMessage::RequestGroupHistory {
            group_id: id.clone(),
            before,
        },
    }
}

fn mark_read(key: &ChatKey) {
    let up_to = {
        let mut s = STATE.lock();
        let Some(chat) = s.chats.get_mut(key) else {
            return;
        };
        if chat.unread == 0 {
            return;
        }
        chat.unread = 0;
        s.generation += 1;
        s.chats.get(key).and_then(Conversation::newest_id)
    };
    if let Some(up_to) = up_to {
        send(match key {
            ChatKey::Direct(uuid) => ClientMessage::MarkDirectRead {
                with_uuid: hyphenate_uuid(uuid),
                up_to,
            },
            ChatKey::Group(id) => ClientMessage::MarkGroupRead {
                group_id: id.clone(),
                up_to,
            },
        });
    }
}

/// Runs `f` over a conversation's lines (oldest first) and whether older
/// ones remain, without copying them.
pub fn with_lines<R>(key: &ChatKey, f: impl FnOnce(&VecDeque<Line>, bool) -> R) -> R {
    let s = STATE.lock();
    match s.chats.get(key) {
        Some(c) => f(&c.lines, c.more),
        None => f(&VecDeque::new(), false),
    }
}

/// Every conversation with a message or a group, newest first.
pub fn conversations() -> Vec<Summary> {
    let s = STATE.lock();
    let mut list: Vec<Summary> = s
        .chats
        .iter()
        .filter(|(_, c)| !c.lines.is_empty() || c.group.is_some())
        .map(|(key, c)| Summary {
            key: key.clone(),
            name: c.name.clone(),
            unread: c.unread,
            last: c
                .lines
                .back()
                .map(|l| format!("{}: {}", l.from_name, l.text)),
            last_at: c
                .last_at()
                .max(c.group.as_ref().map_or(0, |g| g.created_at)),
            members: c.group.as_ref().map_or(0, |g| g.members.len()),
        })
        .collect();
    list.sort_by(|a, b| b.last_at.cmp(&a.last_at).then(a.name.cmp(&b.name)));
    list
}

/// Unread messages across every conversation.
pub fn unread_total() -> u32 {
    STATE.lock().chats.values().map(|c| c.unread).sum()
}

/// Unread messages from one friend or group.
pub fn unread(key: &ChatKey) -> u32 {
    STATE.lock().chats.get(key).map_or(0, |c| c.unread)
}

/// A group's roster: (undashed UUID, name) pairs and the owner's UUID.
pub fn group_members(id: &str) -> Option<(Vec<(String, String)>, String)> {
    let s = STATE.lock();
    let g = s
        .chats
        .get(&ChatKey::Group(id.to_owned()))?
        .group
        .as_ref()?;
    Some((
        g.members
            .iter()
            .map(|p| (undashed(&p.uuid), p.username.clone()))
            .collect(),
        undashed(&g.owner_uuid),
    ))
}

/// Starts a group chat with friends (undashed UUIDs); the server adds us.
pub fn create_group(name: &str, friends: &[String]) -> Result<(), String> {
    let name: String = clean(name).chars().take(MAX_GROUP_NAME_CHARS).collect();
    if name.is_empty() {
        return Err("Name the group first".into());
    }
    if friends.is_empty() {
        return Err("Pick at least one friend".into());
    }
    if friends.len() + 1 > MAX_GROUP_MEMBERS {
        return Err(format!("A group takes {MAX_GROUP_MEMBERS} players at most"));
    }
    let sent = send(ClientMessage::CreateGroup {
        name,
        member_uuids: friends.iter().map(|u| hyphenate_uuid(u)).collect(),
    });
    sent.then_some(())
        .ok_or_else(|| "Not connected to Eternal Friends".into())
}

/// Adds a friend to a group.
pub fn add_to_group(id: &str, friend: &str) -> Result<(), String> {
    if group_members(id).is_some_and(|(m, _)| m.len() >= MAX_GROUP_MEMBERS) {
        return Err(format!("A group takes {MAX_GROUP_MEMBERS} players at most"));
    }
    send(ClientMessage::AddGroupMember {
        group_id: id.to_owned(),
        uuid: hyphenate_uuid(friend),
    })
    .then_some(())
    .ok_or_else(|| "Not connected to Eternal Friends".into())
}

/// Leaves a group chat.
pub fn leave_group(id: &str) -> Result<(), String> {
    send(ClientMessage::LeaveGroup {
        group_id: id.to_owned(),
    })
    .then_some(())
    .ok_or_else(|| "Not connected to Eternal Friends".into())
}

/// New-message lines for the game's chat (taken once).
pub fn take_notices() -> Vec<String> {
    std::mem::take(&mut STATE.lock().notices)
}

/// The friends connection (re)started: its first snapshot asks for the
/// groups and unread counts again, and open chats reload their newest page.
pub(crate) fn connection_started() {
    let mut s = STATE.lock();
    s.synced = false;
    for chat in s.chats.values_mut() {
        chat.history_asked = false;
    }
}

/// After a snapshot: the first one of a connection asks for the chat lists.
pub(crate) fn after_snapshot() {
    let (first, was_open) = {
        let mut s = STATE.lock();
        let first = !s.synced;
        s.synced = true;
        (first, s.open.clone())
    };
    if first {
        send(ClientMessage::RequestGroups);
        send(ClientMessage::RequestUnreadCounts);
        send(ClientMessage::RequestGroupUnreadCounts);
        if let Some(key) = was_open {
            let name = STATE
                .lock()
                .chats
                .get(&key)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            open(&key, &name);
        }
    }
}

/// A friend's name changed or became known (from the friends list).
pub(crate) fn name_friend(uuid: &str, name: &str) {
    let mut s = STATE.lock();
    if let Some(c) = s.chats.get_mut(&ChatKey::Direct(undashed(uuid)))
        && c.name != name
    {
        c.name = name.to_owned();
        s.generation += 1;
    }
}

fn direct_line(m: DirectMessage, mine: bool, from_name: String) -> Line {
    Line {
        id: Some(m.id),
        mine,
        from_name,
        text: m.text,
        sent_at: m.sent_at,
        state: LineState::Sent,
    }
}

fn group_line(m: GroupMessage, mine: bool) -> Line {
    Line {
        id: Some(m.id),
        mine,
        from_name: if mine { "You".into() } else { m.from_name },
        text: m.text,
        sent_at: m.sent_at,
        state: LineState::Sent,
    }
}

/// A message arrived in `key`: stored, counted unread unless on screen, and
/// a chat line for the game.
fn received(s: &mut State, key: ChatKey, line: Line, notice: String) -> bool {
    let on_screen = s.open.as_ref() == Some(&key);
    let chat = s.chats.entry(key).or_default();
    chat.insert(line);
    if !on_screen {
        chat.unread = chat.unread.saturating_add(1);
        s.notices.push(notice);
    }
    s.generation += 1;
    on_screen
}

/// Our own message, confirmed: replaces its sending line.
fn confirmed(s: &mut State, key: ChatKey, nonce: u32, line: Line) {
    let ours = s.pending.remove(&nonce).is_some();
    let chat = s.chats.entry(key).or_default();
    if ours
        && let Some(i) = chat
            .lines
            .iter()
            .position(|l| l.state != LineState::Sent && l.text == line.text)
    {
        chat.lines.remove(i);
    }
    chat.insert(line);
    s.generation += 1;
}

fn history(s: &mut State, key: ChatKey, lines: Vec<Line>, more: bool) {
    let chat = s.chats.entry(key).or_default();
    let had = chat.lines.len();
    for line in lines {
        chat.insert(line);
    }
    // A page before what we held says whether even older ones remain; the
    // newest page says so only when it is all we have.
    if had == 0 || chat.lines.len() > had {
        chat.more = more || chat.lines.len() >= KEEP;
    }
    s.generation += 1;
}

/// Applies a chat message from the friends server.
pub(crate) fn on_message(msg: ServerMessage) {
    let mut mark = None;
    {
        let mut s = STATE.lock();
        match msg {
            ServerMessage::DirectMessageReceived { message, from_name } => {
                let key = ChatKey::Direct(undashed(&message.from_uuid));
                let notice = format!("[{from_name} -> You] {}", message.text);
                s.chats.entry(key.clone()).or_default().name = from_name.clone();
                if received(
                    &mut s,
                    key.clone(),
                    direct_line(message, false, from_name),
                    notice,
                ) {
                    mark = Some(key);
                }
            }
            ServerMessage::DirectMessageSent { message, nonce } => {
                let key = ChatKey::Direct(undashed(&message.to_uuid));
                confirmed(&mut s, key, nonce, direct_line(message, true, "You".into()));
            }
            ServerMessage::DirectMessageRejected { nonce, message, .. }
            | ServerMessage::GroupMessageRejected { nonce, message, .. } => {
                drop(s);
                fail(nonce);
                STATE
                    .lock()
                    .notices
                    .push(format!("Message not sent: {message}"));
                return;
            }
            ServerMessage::DirectHistory {
                with_uuid,
                messages,
                more,
            } => {
                let friend = undashed(&with_uuid);
                let key = ChatKey::Direct(friend.clone());
                let name = s
                    .chats
                    .get(&key)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                let lines = messages
                    .into_iter()
                    .map(|m| {
                        let mine = undashed(&m.from_uuid) != friend;
                        let from = if mine { "You".into() } else { name.clone() };
                        direct_line(m, mine, from)
                    })
                    .collect();
                history(&mut s, key, lines, more);
            }
            ServerMessage::UnreadCounts { unread } => {
                for u in unread {
                    let key = ChatKey::Direct(undashed(&u.from_uuid));
                    if s.open.as_ref() != Some(&key) {
                        s.chats.entry(key).or_default().unread = u.count;
                    }
                }
                s.generation += 1;
            }
            ServerMessage::GroupList { groups } => {
                let ids: Vec<String> = groups.iter().map(|g| g.id.clone()).collect();
                s.chats.retain(|k, _| match k {
                    ChatKey::Group(id) => ids.contains(id),
                    ChatKey::Direct(_) => true,
                });
                for g in groups {
                    set_group(&mut s, g);
                }
                s.generation += 1;
            }
            ServerMessage::GroupUpdated { group } => {
                set_group(&mut s, group);
                s.generation += 1;
            }
            ServerMessage::GroupRemoved { group_id } => {
                let key = ChatKey::Group(group_id);
                if let Some(c) = s.chats.remove(&key) {
                    s.notices.push(format!("You left the group \"{}\"", c.name));
                }
                if s.open.as_ref() == Some(&key) {
                    s.open = None;
                }
                s.generation += 1;
            }
            ServerMessage::GroupMessageReceived { message } => {
                let key = ChatKey::Group(message.group_id.clone());
                let group = s
                    .chats
                    .get(&key)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                let notice = format!("[{group}] {}: {}", message.from_name, message.text);
                if received(&mut s, key.clone(), group_line(message, false), notice) {
                    mark = Some(key);
                }
            }
            ServerMessage::GroupMessageSent { message, nonce } => {
                let key = ChatKey::Group(message.group_id.clone());
                confirmed(&mut s, key, nonce, group_line(message, true));
            }
            ServerMessage::GroupHistory {
                group_id,
                messages,
                more,
            } => {
                let key = ChatKey::Group(group_id);
                let lines = messages
                    .into_iter()
                    .map(|m| {
                        let mine = super::eternal::is_me(&m.from_uuid);
                        group_line(m, mine)
                    })
                    .collect();
                history(&mut s, key, lines, more);
            }
            ServerMessage::GroupUnreadCounts { unread } => {
                for u in unread {
                    let key = ChatKey::Group(u.group_id);
                    if s.open.as_ref() != Some(&key) {
                        s.chats.entry(key).or_default().unread = u.count;
                    }
                }
                s.generation += 1;
            }
            _ => return,
        }
    }
    if let Some(key) = mark {
        // On screen: read as it arrives.
        let mut s = STATE.lock();
        if let Some(c) = s.chats.get_mut(&key) {
            c.unread = 1;
        }
        drop(s);
        mark_read(&key);
    }
}

fn set_group(s: &mut State, g: GroupInfo) {
    let chat = s.chats.entry(ChatKey::Group(g.id.clone())).or_default();
    chat.name = g.name.clone();
    chat.group = Some(g);
}

/// Clears everything (tests, and signing out).
pub fn reset() {
    *STATE.lock() = State::default();
}

#[cfg(test)]
mod tests {
    use eternal_friends_proto::Player;

    use super::*;

    fn dm(id: u64, from: &str, to: &str, text: &str) -> DirectMessage {
        DirectMessage {
            id,
            from_uuid: from.into(),
            to_uuid: to.into(),
            text: text.into(),
            sent_at: id,
        }
    }

    // One test: the store is global.
    #[test]
    fn direct_and_group_chats_keep_order_count_unread_and_notice() {
        reset();
        let alex = "aaaaaaaa-0000-0000-0000-000000000001";
        let me = "bbbbbbbb-0000-0000-0000-000000000002";
        let key = ChatKey::Direct(undashed(alex));

        // A message while the chat is closed: unread and a chat line.
        on_message(ServerMessage::DirectMessageReceived {
            message: dm(5, alex, me, "hi"),
            from_name: "Alex".into(),
        });
        assert_eq!(unread(&key), 1);
        assert_eq!(take_notices(), ["[Alex -> You] hi"]);

        // History arrives out of order and overlapping; lines stay in id
        // order without duplicates.
        on_message(ServerMessage::DirectHistory {
            with_uuid: alex.into(),
            messages: vec![dm(3, me, alex, "yo"), dm(5, alex, me, "hi")],
            more: true,
        });
        with_lines(&key, |lines, more| {
            assert!(more);
            let texts: Vec<_> = lines.iter().map(|l| (l.text.as_str(), l.mine)).collect();
            assert_eq!(texts, [("yo", true), ("hi", false)]);
        });

        // Clean text: no control characters or section signs, capped.
        assert_eq!(clean("  a§b\u{7}c  "), "abc");
        assert_eq!(clean(&"x".repeat(400)).len(), MAX_DM_CHARS);

        // A group: listed, its messages counted, our own confirmed in place.
        let group = GroupInfo {
            id: "g1".into(),
            name: "Builders".into(),
            owner_uuid: me.into(),
            members: vec![
                Player {
                    uuid: me.into(),
                    username: "Me".into(),
                },
                Player {
                    uuid: alex.into(),
                    username: "Alex".into(),
                },
            ],
            created_at: 1,
        };
        on_message(ServerMessage::GroupList {
            groups: vec![group],
        });
        let g = ChatKey::Group("g1".into());
        on_message(ServerMessage::GroupMessageReceived {
            message: GroupMessage {
                id: 9,
                group_id: "g1".into(),
                from_uuid: alex.into(),
                from_name: "Alex".into(),
                text: "dig here".into(),
                sent_at: 9,
            },
        });
        assert_eq!(unread(&g), 1);
        assert_eq!(take_notices(), ["[Builders] Alex: dig here"]);
        assert_eq!(unread_total(), 2);
        let list = conversations();
        assert_eq!(list[0].name, "Builders");
        assert_eq!(list[0].members, 2);
        assert_eq!(list[1].last.as_deref(), Some("Alex: hi"));

        // Leaving removes it.
        on_message(ServerMessage::GroupRemoved {
            group_id: "g1".into(),
        });
        assert_eq!(unread(&g), 0);
        assert_eq!(take_notices(), ["You left the group \"Builders\""]);
        assert!(create_group("", &["x".into()]).is_err());
        assert!(create_group("Team", &vec!["x".into(); MAX_GROUP_MEMBERS]).is_err());
        reset();
    }
}
