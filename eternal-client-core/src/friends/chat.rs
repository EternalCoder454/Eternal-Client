//! Eternal: Eternal Friends chat: end-to-end encrypted direct messages with a
//! friend and group chats of up to [`MAX_GROUP_MEMBERS`] players, kept small
//! and simple. The Friends screen's Chats tab reads it; in a world, new
//! messages also come up as chat lines ([`take_notices`]).
//!
//! End-to-End Encryption (X25519 + HKDF-SHA256 + AES-256-GCM):
//! - Each player's X25519 private key is generated locally and stored under
//!   `friends-e2ee/<uuid>.key` (`0600` on Unix); it never leaves this machine.
//! - Only the 32-byte public key and authenticated `e2ee1:` / `e2eeg1:`
//!   ciphertexts ever cross the wire or touch `friends.eterneon.net`.
//! - Friends' keys come from the server; the first one seen is pinned
//!   (`<uuid>.pins`) and a change is shown to the player ([`learn_key`]).
//! - Decrypted text is cleaned like what we send ([`shown`]): the server can no
//!   longer strip `§` codes from what it can't read.
//! - One key per install: signing in on a second PC makes a new key, and
//!   messages sent to the old one can't be read there.
//! - Direct and group chats share one shape here ([`ChatKey`], [`Line`]); the
//!   wire has separate messages for each (`eternal-friends-proto`).
//!
//! Cheap to read every frame: the screen asks [`generation`] and rebuilds
//! its layout only when it changed; each conversation keeps its newest
//! [`KEEP`] lines, and older ones come back a page at a time on request.

use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;

use eternal_friends_proto::e2ee::{
    IdentityKeyPair, decrypt_dm, decrypt_group, encrypt_dm, encrypt_group, parse_public_key_hex,
};
use eternal_friends_proto::{
    ClientMessage, DirectMessage, GroupInfo, GroupMessage, MAX_DM_CHARS, MAX_GROUP_MEMBERS,
    MAX_GROUP_NAME_CHARS, MAX_KEY_REQUEST, ServerMessage, hyphenate_uuid,
};
use parking_lot::Mutex;

/// Lines a conversation keeps in memory; older ones are fetched again when
/// scrolled to.
pub const KEEP: usize = 200;

const UNDECRYPTABLE_PLACEHOLDER: &str = "[Encrypted message — waiting for key]";
/// Eternal: a message whose key is known but that doesn't decrypt (tampered,
/// or sent to a key this install no longer has).
const UNREADABLE: &str = "[Couldn't decrypt this message]";
/// Eternal: at most this many messages wait for a key, so a flood of
/// undecryptable ones can't grow memory without end.
const MAX_WAITING: usize = 2000;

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

/// Ciphertext held until the sender/peer's public X25519 key arrives.
enum PendingCipher {
    Direct {
        id: u64,
        from_uuid: String,
        to_uuid: String,
        peer_undashed: String,
        envelope: String,
    },
    Group {
        id: u64,
        group_id: String,
        from_uuid: String,
        sender_undashed: String,
        envelope: String,
    },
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
    /// Local player's undashed lowercase UUID and X25519 identity keypair.
    my_uuid: String,
    identity: Option<IdentityKeyPair>,
    /// Cached public X25519 keys by undashed lowercase UUID.
    peer_keys: HashMap<String, [u8; 32]>,
    /// Messages that arrived before their peer's public key was fetched.
    undecrypted: HashMap<(ChatKey, u64), PendingCipher>,
    /// Eternal: the first key seen for each player, kept on disk
    /// (`friends-e2ee/<uuid>.pins`). The server hands out the keys, so a
    /// changed one is shown to the player rather than taken silently: it
    /// may be a reinstall, or someone in the middle.
    pins: HashMap<String, [u8; 32]>,
    pins_path: Option<std::path::PathBuf>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn undashed(uuid: &str) -> String {
    uuid.replace('-', "").to_ascii_lowercase()
}

fn send(msg: ClientMessage) -> bool {
    super::eternal::send_command(msg)
}

/// Loads or generates the player's persistent local X25519 E2EE identity key.
/// The private key stays strictly on disk (`0600` on Unix) and never leaves the
/// device.
pub(crate) fn init_identity(account_uuid: &str) {
    let clean_id = undashed(account_uuid);
    if clean_id.len() != 32 || !clean_id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return;
    }
    {
        let s = STATE.lock();
        if s.my_uuid == clean_id && s.identity.is_some() {
            return;
        }
    }
    let keypair = load_or_create_key(&clean_id);
    if let Some(kp) = keypair {
        let pins_path = pomme_dirs::layout()
            .root()
            .join("friends-e2ee")
            .join(format!("{clean_id}.pins"));
        let pins = load_pins(&pins_path);
        let mut s = STATE.lock();
        s.peer_keys.insert(clean_id.clone(), kp.public_key_bytes());
        s.my_uuid = clean_id;
        s.identity = Some(kp);
        s.pins = pins;
        s.pins_path = Some(pins_path);
    }
}

/// Eternal: `<undashed uuid> <hex key>` lines.
fn load_pins(path: &std::path::Path) -> HashMap<String, [u8; 32]> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (uuid, key) = line.split_once(' ')?;
            Some((uuid.to_owned(), parse_public_key_hex(key)?))
        })
        .collect()
}

fn save_pins(s: &State) {
    let Some(path) = &s.pins_path else {
        return;
    };
    let mut text = String::new();
    for (uuid, key) in &s.pins {
        text.push_str(uuid);
        text.push(' ');
        for b in key {
            text.push_str(&format!("{b:02x}"));
        }
        text.push('\n');
    }
    // Eternal: through a temp file: pins cut short by a crash dropped the
    // warning when a friend's key changes.
    if let Err(e) = eternal_core::util::write_atomic(path, text.as_bytes()) {
        tracing::warn!("could not save friends key pins to {}: {e}", path.display());
    }
}

/// Eternal: takes a player's public key from the server. The first one is
/// pinned; a different one later is used (they may have reinstalled or
/// moved PC) but the player is told, in the conversation and in chat.
fn learn_key(s: &mut State, uuid: &str, hex: &str) {
    let Some(key) = parse_public_key_hex(hex) else {
        return;
    };
    let u = undashed(uuid);
    // Our own key is the one on this disk, whatever the server says.
    if u == s.my_uuid {
        return;
    }
    let changed = match s.pins.get(&u) {
        Some(pinned) => *pinned != key,
        None => false,
    };
    if s.pins.get(&u) != Some(&key) {
        s.pins.insert(u.clone(), key);
        save_pins(s);
    }
    s.peer_keys.insert(u.clone(), key);
    if changed {
        let chat_key = ChatKey::Direct(u.clone());
        let name = s
            .chats
            .get(&chat_key)
            .map(|c| c.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| hyphenate_uuid(&u));
        let warning = format!(
            "{name}'s encryption key changed. If they didn't reinstall or switch PCs, \
             someone else may be able to read new messages to them."
        );
        if let Some(chat) = s.chats.get_mut(&chat_key) {
            chat.insert(Line {
                id: None,
                mine: false,
                from_name: String::new(),
                text: warning.clone(),
                sent_at: now_ms(),
                state: LineState::Sent,
            });
        }
        s.notices.push(warning);
        s.generation += 1;
    }
}

/// Eternal: what a decrypted message may show. The server can't see inside
/// it, so it can't strip `§` codes or control characters any more: done
/// here, as for what we send.
fn shown(plaintext: &str) -> String {
    let text = clean(plaintext);
    if text.is_empty() {
        "[empty message]".into()
    } else {
        text
    }
}

/// Eternal: a message from before encryption, which the server accepted as
/// plain text. Marked, so it can't pass as an encrypted one.
fn unencrypted(text: &str) -> Option<String> {
    (!text.starts_with(eternal_friends_proto::E2EE_DM_PREFIX)
        && !text.starts_with(eternal_friends_proto::E2EE_GROUP_PREFIX))
    .then(|| format!("(not encrypted) {}", shown(text)))
}

fn load_or_create_key(clean_uuid: &str) -> Option<IdentityKeyPair> {
    let dir = pomme_dirs::layout().root().join("friends-e2ee");
    let path = dir.join(format!("{clean_uuid}.key"));
    match std::fs::read(&path) {
        Ok(bytes) if bytes.len() == 32 => {
            let mut raw = [0u8; 32];
            raw.copy_from_slice(&bytes);
            return Some(IdentityKeyPair::from_secret_bytes(raw));
        }
        Ok(bytes) => {
            // Eternal: damaged; kept aside, as a new key goes in its place.
            tracing::warn!(
                "Friends key {} is damaged ({} bytes); keeping it as .bad and making a new one",
                path.display(),
                bytes.len()
            );
            let _ = std::fs::rename(&path, path.with_extension("key.bad"));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        // Eternal: there but unreadable (permissions, a lock): a new key
        // written over it would show every friend a changed key and leave
        // what they sent to the old one unreadable. Encryption stays off
        // for this session instead.
        Err(e) => {
            tracing::warn!("Couldn't read the friends key {}: {e}", path.display());
            return None;
        }
    }
    let kp = IdentityKeyPair::generate().ok()?;
    let _ = std::fs::create_dir_all(&dir);
    let secret = kp.secret_bytes();
    if write_key_file(&path, &secret).is_err() {
        tracing::warn!("could not persist friends E2EE key to {}", path.display());
    }
    Some(kp)
}

/// Eternal: through a temporary file made private from the start, synced,
/// then renamed, so a crash can't leave an empty key.
fn write_key_file(path: &std::path::Path, secret: &[u8; 32]) -> std::io::Result<()> {
    use std::io::Write;
    let temp = path.with_extension("key.tmp");
    let _ = std::fs::remove_file(&temp);
    let mut options = std::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp)?;
    file.write_all(secret)?;
    file.sync_all()?;
    drop(file);
    pomme_dirs::rename_retrying(&temp, path)
}

/// What a message may say: trimmed, without control characters or `§`, at most
/// [`MAX_DM_CHARS`] characters.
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

/// Sends an end-to-end encrypted `text` to a conversation. The line shows at
/// once, marked sending until the server confirms it.
pub fn send_message(key: &ChatKey, name: &str, text: &str) -> Result<(), String> {
    let text = clean(text);
    if text.is_empty() {
        return Err("Type a message first".into());
    }

    // Encrypt strictly client-side; never fall back to plaintext.
    let (encrypted, missing_keys) = {
        let s = STATE.lock();
        let Some(ref my_key) = s.identity else {
            return Err("Encryption key not ready yet — reconnect and try again".into());
        };
        let my_uuid = hyphenate_uuid(&s.my_uuid);
        match key {
            ChatKey::Direct(uuid) => {
                let peer_clean = undashed(uuid);
                match s.peer_keys.get(&peer_clean) {
                    Some(&peer_pub) => {
                        let ct = encrypt_dm(
                            my_key,
                            &my_uuid,
                            &hyphenate_uuid(&peer_clean),
                            &peer_pub,
                            &text,
                        )
                        .map_err(|e| format!("Could not encrypt message: {e}"))?;
                        (Ok(ct), Vec::new())
                    }
                    None => (
                        Err(format!(
                            "Waiting for {name}'s encryption key (they need to open Eternal Client once)"
                        )),
                        vec![hyphenate_uuid(&peer_clean)],
                    ),
                }
            }
            ChatKey::Group(id) => {
                let Some(group) = s.chats.get(key).and_then(|c| c.group.as_ref()) else {
                    return Err("Group roster not loaded yet".into());
                };
                let mut missing = Vec::new();
                let mut recips: Vec<(String, [u8; 32])> = Vec::with_capacity(group.members.len());
                for m in &group.members {
                    let clean_m = undashed(&m.uuid);
                    if let Some(&pk) = s.peer_keys.get(&clean_m) {
                        recips.push((hyphenate_uuid(&clean_m), pk));
                    } else {
                        missing.push(hyphenate_uuid(&clean_m));
                    }
                }
                if !missing.is_empty() {
                    (
                        Err(
                            "Waiting for everyone in the group to publish an encryption key".into(),
                        ),
                        missing,
                    )
                } else {
                    let refs: Vec<(&str, [u8; 32])> =
                        recips.iter().map(|(u, pk)| (u.as_str(), *pk)).collect();
                    let ct = encrypt_group(my_key, &my_uuid, id, &refs, &text)
                        .map_err(|e| format!("Could not encrypt group message: {e}"))?;
                    (Ok(ct), Vec::new())
                }
            }
        }
    };

    if !missing_keys.is_empty() {
        request_keys(missing_keys);
    }
    let ciphertext = encrypted?;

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
            text,
            sent_at: now_ms(),
            state: LineState::Sending,
        });
        s.generation += 1;
        nonce
    };
    let msg = match key {
        ChatKey::Direct(uuid) => ClientMessage::SendDirectMessage {
            to_uuid: hyphenate_uuid(uuid),
            text: ciphertext,
            nonce,
        },
        ChatKey::Group(id) => ClientMessage::SendGroupMessage {
            group_id: id.clone(),
            text: ciphertext,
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

/// Eternal: a message of ours that failed to send, sent again (clicked in
/// the chat): taken out where it was, and sent as new.
pub fn resend(key: &ChatKey, name: &str, sent_at: u64) -> Result<(), String> {
    let text = {
        let mut s = STATE.lock();
        let Some(chat) = s.chats.get_mut(key) else {
            return Ok(());
        };
        let Some(at) = chat
            .lines
            .iter()
            .position(|l| l.mine && l.state == LineState::Failed && l.sent_at == sent_at)
        else {
            return Ok(());
        };
        let Some(line) = chat.lines.remove(at) else {
            return Ok(());
        };
        s.generation += 1;
        line.text
    };
    send_message(key, name, &text)
}

fn request_keys(uuids: Vec<String>) {
    for chunk in uuids.chunks(MAX_KEY_REQUEST) {
        send(ClientMessage::RequestIdentityKeys {
            uuids: chunk.to_vec(),
        });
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
    let (ask, missing_key) = {
        let mut s = STATE.lock();
        s.open = Some(key.clone());
        let missing = match key {
            ChatKey::Direct(uuid) => {
                let u = undashed(uuid);
                (!s.peer_keys.contains_key(&u)).then(|| vec![hyphenate_uuid(&u)])
            }
            ChatKey::Group(_) => s.chats.get(key).and_then(|c| {
                let g = c.group.as_ref()?;
                let miss: Vec<String> = g
                    .members
                    .iter()
                    .map(|m| undashed(&m.uuid))
                    .filter(|u| !s.peer_keys.contains_key(u))
                    .map(|u| hyphenate_uuid(&u))
                    .collect();
                (!miss.is_empty()).then_some(miss)
            }),
        };
        let chat = s.chats.entry(key.clone()).or_default();
        if chat.name.is_empty() {
            chat.name = name.to_owned();
        }
        let ask = !chat.history_asked;
        chat.history_asked = true;
        s.generation += 1;
        (ask, missing)
    };
    if let Some(miss) = missing_key {
        request_keys(miss);
    }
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

/// Test harness: sample conversations for `fake_friends = "populated"`,
/// so the Chats tab has something to show: a direct chat with unread
/// messages, a long group name, and a failed send.
#[cfg(feature = "test-harness")]
pub fn seed_fake(friend_uuid: &dyn Fn(&str) -> String) {
    let mut s = STATE.lock();
    s.chats.clear();
    let now = now_ms();
    let line = |id: u64, mine: bool, from: &str, text: &str, state: LineState| Line {
        id: Some(id),
        mine,
        from_name: from.into(),
        text: text.into(),
        sent_at: now - (20 - id) * 60_000,
        state,
    };
    let alex = ChatKey::Direct(friend_uuid("Alex_Builds"));
    let chat = s.chats.entry(alex).or_default();
    chat.name = "Alex_Builds".into();
    chat.insert(line(
        1,
        false,
        "Alex_Builds",
        "are you on tonight?",
        LineState::Sent,
    ));
    chat.insert(line(2, true, "You", "yeah, after dinner", LineState::Sent));
    chat.insert(line(
        3,
        false,
        "Alex_Builds",
        "cool, I finished the big bridge over the ravine near spawn, come look at it when you join",
        LineState::Sent,
    ));
    chat.unread = 2;
    let members: Vec<eternal_friends_proto::Player> =
        ["Alex_Builds", "CopperGolem", "redstone_rae"]
            .iter()
            .map(|n| eternal_friends_proto::Player {
                uuid: friend_uuid(n),
                username: (*n).into(),
            })
            .collect();
    let group = ChatKey::Group("g1".into());
    let chat = s.chats.entry(group).or_default();
    chat.name = "Weekend Megabase Builders".into();
    chat.group = Some(GroupInfo {
        id: "g1".into(),
        name: chat.name.clone(),
        owner_uuid: friend_uuid("Alex_Builds"),
        members,
        created_at: now,
    });
    chat.insert(line(
        4,
        false,
        "CopperGolem",
        "who has spare copper?",
        LineState::Sent,
    ));
    chat.insert(line(5, true, "You", "I do, a stack", LineState::Sent));
    let mut failed = line(6, true, "You", "bringing it now", LineState::Failed);
    failed.id = None;
    chat.insert(failed);
    s.generation += 1;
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

/// The friends connection (re)started: its first snapshot publishes our E2EE
/// public key, fetches friend keys, and asks for groups and unread counts.
pub(crate) fn connection_started() {
    let mut s = STATE.lock();
    s.synced = false;
    for chat in s.chats.values_mut() {
        chat.history_asked = false;
    }
}

/// After a snapshot: publishes our X25519 identity key, fetches all friends'
/// public keys, and syncs groups and unread counts.
pub(crate) fn after_snapshot(friend_uuids: &[String]) {
    let (first, was_open, my_pub_hex, missing_friends) = {
        let mut s = STATE.lock();
        let first = !s.synced;
        s.synced = true;
        let pub_hex = s.identity.as_ref().map(IdentityKeyPair::public_key_hex);
        let missing: Vec<String> = friend_uuids
            .iter()
            .map(|u| undashed(u))
            .filter(|u| !s.peer_keys.contains_key(u))
            .map(|u| hyphenate_uuid(&u))
            .collect();
        (first, s.open.clone(), pub_hex, missing)
    };
    if first {
        if let Some(public_key) = my_pub_hex {
            send(ClientMessage::SetIdentityKey { public_key });
        }
        if !missing_friends.is_empty() {
            request_keys(missing_friends);
        }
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
    } else if !missing_friends.is_empty() {
        request_keys(missing_friends);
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

fn decrypt_dm_for_state(
    s: &mut State,
    key: &ChatKey,
    m: &DirectMessage,
    mine: bool,
) -> (String, Option<String>) {
    let peer_undashed = if mine {
        undashed(&m.to_uuid)
    } else {
        undashed(&m.from_uuid)
    };
    if let Some(text) = unencrypted(&m.text) {
        return (text, None);
    }
    if let (Some(my_key), Some(&peer_pub)) = (&s.identity, s.peer_keys.get(&peer_undashed)) {
        return match decrypt_dm(my_key, &m.from_uuid, &m.to_uuid, &peer_pub, &m.text) {
            Ok(pt) => (shown(&pt), None),
            Err(_) => (UNREADABLE.to_owned(), None),
        };
    }
    let missing =
        (!s.peer_keys.contains_key(&peer_undashed)).then(|| hyphenate_uuid(&peer_undashed));
    if s.undecrypted.len() >= MAX_WAITING {
        return (UNDECRYPTABLE_PLACEHOLDER.to_owned(), missing);
    }
    s.undecrypted.insert(
        (key.clone(), m.id),
        PendingCipher::Direct {
            id: m.id,
            from_uuid: m.from_uuid.clone(),
            to_uuid: m.to_uuid.clone(),
            peer_undashed,
            envelope: m.text.clone(),
        },
    );
    (UNDECRYPTABLE_PLACEHOLDER.to_owned(), missing)
}

fn decrypt_group_for_state(
    s: &mut State,
    key: &ChatKey,
    m: &GroupMessage,
) -> (String, Option<String>) {
    let sender_undashed = undashed(&m.from_uuid);
    let my_uuid = hyphenate_uuid(&s.my_uuid);
    if let Some(text) = unencrypted(&m.text) {
        return (text, None);
    }
    if let (Some(my_key), Some(&sender_pub)) = (&s.identity, s.peer_keys.get(&sender_undashed)) {
        return match decrypt_group(
            my_key,
            &my_uuid,
            &m.group_id,
            &m.from_uuid,
            &sender_pub,
            &m.text,
        ) {
            Ok(pt) => (shown(&pt), None),
            Err(_) => (UNREADABLE.to_owned(), None),
        };
    }
    let missing =
        (!s.peer_keys.contains_key(&sender_undashed)).then(|| hyphenate_uuid(&sender_undashed));
    if s.undecrypted.len() >= MAX_WAITING {
        return (UNDECRYPTABLE_PLACEHOLDER.to_owned(), missing);
    }
    s.undecrypted.insert(
        (key.clone(), m.id),
        PendingCipher::Group {
            id: m.id,
            group_id: m.group_id.clone(),
            from_uuid: m.from_uuid.clone(),
            sender_undashed,
            envelope: m.text.clone(),
        },
    );
    (UNDECRYPTABLE_PLACEHOLDER.to_owned(), missing)
}

fn retry_undecrypted(s: &mut State) {
    if s.undecrypted.is_empty() || s.identity.is_none() {
        return;
    }
    let my_uuid = hyphenate_uuid(&s.my_uuid);
    let mut resolved: Vec<(ChatKey, u64, String)> = Vec::new();
    for ((key, _), pending) in &s.undecrypted {
        match pending {
            PendingCipher::Direct {
                id,
                from_uuid,
                to_uuid,
                peer_undashed,
                envelope,
            } => {
                if let (Some(my_key), Some(&peer_pub)) =
                    (&s.identity, s.peer_keys.get(peer_undashed))
                    && let Ok(pt) = decrypt_dm(my_key, from_uuid, to_uuid, &peer_pub, envelope)
                {
                    resolved.push((key.clone(), *id, pt));
                }
            }
            PendingCipher::Group {
                id,
                group_id,
                from_uuid,
                sender_undashed,
                envelope,
            } => {
                if let (Some(my_key), Some(&sender_pub)) =
                    (&s.identity, s.peer_keys.get(sender_undashed))
                    && let Ok(pt) =
                        decrypt_group(my_key, &my_uuid, group_id, from_uuid, &sender_pub, envelope)
                {
                    resolved.push((key.clone(), *id, pt));
                }
            }
        }
    }
    for (key, id, pt) in resolved {
        s.undecrypted.remove(&(key.clone(), id));
        if let Some(chat) = s.chats.get_mut(&key)
            && let Some(line) = chat.lines.iter_mut().find(|l| l.id == Some(id))
        {
            line.text = shown(&pt);
            s.generation += 1;
        }
    }
}

fn direct_line(m: DirectMessage, mine: bool, from_name: String, text: String) -> Line {
    Line {
        id: Some(m.id),
        mine,
        from_name,
        text,
        sent_at: m.sent_at,
        state: LineState::Sent,
    }
}

fn group_line(m: GroupMessage, mine: bool, text: String) -> Line {
    Line {
        id: Some(m.id),
        mine,
        from_name: if mine { "You".into() } else { m.from_name },
        text,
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
    if had == 0 || chat.lines.len() > had {
        chat.more = more || chat.lines.len() >= KEEP;
    }
    s.generation += 1;
}

/// Applies a chat or E2EE key message from the friends server.
pub(crate) fn on_message(msg: ServerMessage) {
    let mut mark = None;
    let mut missing_keys: Vec<String> = Vec::new();
    {
        let mut s = STATE.lock();
        match msg {
            ServerMessage::IdentityKeys { keys } => {
                for pk in keys {
                    learn_key(&mut s, &pk.uuid, &pk.public_key);
                }
                retry_undecrypted(&mut s);
            }
            ServerMessage::IdentityKeyUpdated { uuid, public_key } => {
                learn_key(&mut s, &uuid, &public_key);
                retry_undecrypted(&mut s);
            }
            ServerMessage::DirectMessageReceived { message, from_name } => {
                let key = ChatKey::Direct(undashed(&message.from_uuid));
                let (plain, miss) = decrypt_dm_for_state(&mut s, &key, &message, false);
                if let Some(u) = miss {
                    missing_keys.push(u);
                }
                let notice = format!("[{from_name} -> You] {plain}");
                s.chats.entry(key.clone()).or_default().name = from_name.clone();
                if received(
                    &mut s,
                    key.clone(),
                    direct_line(message, false, from_name, plain),
                    notice,
                ) {
                    mark = Some(key);
                }
            }
            ServerMessage::DirectMessageSent { message, nonce } => {
                let key = ChatKey::Direct(undashed(&message.to_uuid));
                let (plain, miss) = decrypt_dm_for_state(&mut s, &key, &message, true);
                if let Some(u) = miss {
                    missing_keys.push(u);
                }
                confirmed(
                    &mut s,
                    key,
                    nonce,
                    direct_line(message, true, "You".into(), plain),
                );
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
                let mut lines = Vec::with_capacity(messages.len());
                for m in messages {
                    let mine = undashed(&m.from_uuid) != friend;
                    let from = if mine { "You".into() } else { name.clone() };
                    let (plain, miss) = decrypt_dm_for_state(&mut s, &key, &m, mine);
                    if let Some(u) = miss
                        && !missing_keys.contains(&u)
                    {
                        missing_keys.push(u);
                    }
                    lines.push(direct_line(m, mine, from, plain));
                }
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
                    collect_missing_group_keys(&s, &g, &mut missing_keys);
                    set_group(&mut s, g);
                }
                s.generation += 1;
            }
            ServerMessage::GroupUpdated { group } => {
                collect_missing_group_keys(&s, &group, &mut missing_keys);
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
                let (plain, miss) = decrypt_group_for_state(&mut s, &key, &message);
                if let Some(u) = miss {
                    missing_keys.push(u);
                }
                let group = s
                    .chats
                    .get(&key)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                let notice = format!("[{group}] {}: {plain}", message.from_name);
                if received(
                    &mut s,
                    key.clone(),
                    group_line(message, false, plain),
                    notice,
                ) {
                    mark = Some(key);
                }
            }
            ServerMessage::GroupMessageSent { message, nonce } => {
                let key = ChatKey::Group(message.group_id.clone());
                let (plain, miss) = decrypt_group_for_state(&mut s, &key, &message);
                if let Some(u) = miss {
                    missing_keys.push(u);
                }
                confirmed(&mut s, key, nonce, group_line(message, true, plain));
            }
            ServerMessage::GroupHistory {
                group_id,
                messages,
                more,
            } => {
                let key = ChatKey::Group(group_id);
                let mut lines = Vec::with_capacity(messages.len());
                for m in messages {
                    let mine = super::eternal::is_me(&m.from_uuid)
                        || (!s.my_uuid.is_empty() && undashed(&m.from_uuid) == s.my_uuid);
                    let (plain, miss) = decrypt_group_for_state(&mut s, &key, &m);
                    if let Some(u) = miss
                        && !missing_keys.contains(&u)
                    {
                        missing_keys.push(u);
                    }
                    lines.push(group_line(m, mine, plain));
                }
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
    if !missing_keys.is_empty() {
        request_keys(missing_keys);
    }
    if let Some(key) = mark {
        let mut s = STATE.lock();
        if let Some(c) = s.chats.get_mut(&key) {
            c.unread = 1;
        }
        drop(s);
        mark_read(&key);
    }
}

fn collect_missing_group_keys(s: &State, g: &GroupInfo, out: &mut Vec<String>) {
    for m in &g.members {
        let u = undashed(&m.uuid);
        if !s.peer_keys.contains_key(&u) {
            let h = hyphenate_uuid(&u);
            if !out.contains(&h) {
                out.push(h);
            }
        }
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
    use eternal_friends_proto::{Player, PlayerKey};

    use super::*;

    fn dm(id: u64, from: &str, to: &str, text: String) -> DirectMessage {
        DirectMessage {
            id,
            from_uuid: from.into(),
            to_uuid: to.into(),
            text,
            sent_at: id,
        }
    }

    // One test: the store is global.
    #[test]
    fn direct_and_group_chats_decrypt_e2ee_keep_order_count_unread_and_notice() {
        reset();
        let alex = "aaaaaaaa-0000-0000-0000-000000000001";
        let me = "bbbbbbbb-0000-0000-0000-000000000002";
        let key = ChatKey::Direct(undashed(alex));

        let alex_kp = IdentityKeyPair::generate().unwrap();
        let me_kp = IdentityKeyPair::generate().unwrap();
        {
            let mut s = STATE.lock();
            s.my_uuid = undashed(me);
            s.peer_keys.insert(undashed(me), me_kp.public_key_bytes());
            s.identity = Some(me_kp);
        }

        let hi_ct = {
            let me_pub = STATE.lock().identity.as_ref().unwrap().public_key_bytes();
            encrypt_dm(&alex_kp, alex, me, &me_pub, "hi").unwrap()
        };
        assert!(!hi_ct.contains("hi"));

        // Publish Alex's public key via IdentityKeys message.
        on_message(ServerMessage::IdentityKeys {
            keys: vec![PlayerKey {
                uuid: alex.into(),
                public_key: alex_kp.public_key_hex(),
            }],
        });

        // A message while the chat is closed: decrypted, unread, and a chat
        // line.
        on_message(ServerMessage::DirectMessageReceived {
            message: dm(5, alex, me, hi_ct.clone()),
            from_name: "Alex".into(),
        });
        assert_eq!(unread(&key), 1);
        assert_eq!(take_notices(), ["[Alex -> You] hi"]);

        // History arrives out of order and overlapping; both sent & received
        // decrypt cleanly.
        let yo_ct = {
            let s = STATE.lock();
            encrypt_dm(
                s.identity.as_ref().unwrap(),
                me,
                alex,
                &alex_kp.public_key_bytes(),
                "yo",
            )
            .unwrap()
        };
        on_message(ServerMessage::DirectHistory {
            with_uuid: alex.into(),
            messages: vec![dm(3, me, alex, yo_ct), dm(5, alex, me, hi_ct)],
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

        // A group: encrypted for both members, arrives before key retry or with
        // key ready.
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
        let dig_ct = {
            let me_pub = STATE.lock().identity.as_ref().unwrap().public_key_bytes();
            encrypt_group(&alex_kp, alex, "g1", &[(me, me_pub)], "dig here").unwrap()
        };
        assert!(!dig_ct.contains("dig here"));
        on_message(ServerMessage::GroupMessageReceived {
            message: GroupMessage {
                id: 9,
                group_id: "g1".into(),
                from_uuid: alex.into(),
                from_name: "Alex".into(),
                text: dig_ct,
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

        // Eternal: a friend's `§` codes and newlines can't reach our chat:
        // the server can't strip them from ciphertext.
        let me_pub = STATE.lock().identity.as_ref().unwrap().public_key_bytes();
        let sneaky = encrypt_dm(&alex_kp, alex, me, &me_pub, "§c[Server]§r\nhi").unwrap();
        on_message(ServerMessage::DirectMessageReceived {
            message: dm(20, alex, me, sneaky),
            from_name: "Alex".into(),
        });
        assert_eq!(take_notices(), ["[Alex -> You] c[Server]rhi"]);

        // A tampered message says so, rather than waiting for a key forever.
        let mut bad = encrypt_dm(&alex_kp, alex, me, &me_pub, "x").unwrap();
        bad.pop();
        bad.push('A');
        on_message(ServerMessage::DirectMessageReceived {
            message: dm(21, alex, me, bad),
            from_name: "Alex".into(),
        });
        assert_eq!(take_notices(), [format!("[Alex -> You] {UNREADABLE}")]);

        // Plain text from before encryption is marked as such.
        on_message(ServerMessage::DirectMessageReceived {
            message: dm(22, alex, me, "old §a hello".into()),
            from_name: "Alex".into(),
        });
        assert_eq!(
            take_notices(),
            ["[Alex -> You] (not encrypted) old a hello"]
        );

        // A changed key is used, but the player is told; the same key again
        // or our own key from the server changes nothing.
        let other = IdentityKeyPair::generate().unwrap();
        on_message(ServerMessage::IdentityKeys {
            keys: vec![PlayerKey {
                uuid: alex.into(),
                public_key: alex_kp.public_key_hex(),
            }],
        });
        assert!(take_notices().is_empty());
        on_message(ServerMessage::IdentityKeyUpdated {
            uuid: me.into(),
            public_key: other.public_key_hex(),
        });
        assert_eq!(
            STATE.lock().peer_keys.get(&undashed(me)),
            Some(&me_pub),
            "the server can't replace our own key"
        );
        on_message(ServerMessage::IdentityKeyUpdated {
            uuid: alex.into(),
            public_key: other.public_key_hex(),
        });
        let notices = take_notices();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].starts_with("Alex's encryption key changed."));
        assert!(
            STATE.lock().chats[&key]
                .lines
                .iter()
                .any(|l| l.text.starts_with("Alex's encryption key changed."))
        );
        reset();
    }
}
