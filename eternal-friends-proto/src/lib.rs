//! Eternal: the wire types of Eternal Friends, shared by the client and the
//! `eternal-friends` server (in the separate `eternal-services` repository,
//! which depends on this crate by git revision). Plain `serde` types, no I/O.
//! The design is `docs/eternal/FRIENDS_PLAN.md` (local, not in git).
//!
//! - HTTP: `POST /v1/auth/challenge` takes [`ChallengeRequest`] and answers
//!   [`ChallengeResponse`]; the client then joins Mojang's session server with
//!   that `server_id`, and `POST /v1/auth/verify` takes [`VerifyRequest`] and
//!   answers [`VerifyResponse`] (the server checks Mojang's `hasJoined`).
//! - WebSocket `GET /v1/ws` with `Authorization: Bearer <token>`: JSON text
//!   frames, [`ClientMessage`] up and [`ServerMessage`] down.
//!
//! How to add a message: a variant on [`ClientMessage`] or [`ServerMessage`],
//! a round-trip case in this crate's tests, then its handling in the server's
//! hub and the client's `EternalProvider`. Bump [`PROTOCOL_VERSION`] when an
//! old peer would misread it.

use serde::{Deserialize, Serialize};

/// Sent by the client in its WebSocket URL (`?v=`); the server refuses a
/// version it can't speak.
pub const PROTOCOL_VERSION: u32 = 1;

/// The friends a player may have.
pub const MAX_FRIENDS: usize = 200;
/// Friend requests a player may send per hour.
pub const MAX_REQUESTS_PER_HOUR: usize = 20;
/// Guests a shared world takes.
pub const MAX_ROOM_GUESTS: u8 = 8;
/// How long an auth challenge stays valid.
pub const CHALLENGE_TTL_SECS: u64 = 60;
/// How long a session lasts without use (sliding).
pub const SESSION_TTL_SECS: u64 = 14 * 24 * 60 * 60;
/// How long an invite stays valid.
pub const INVITE_TTL_SECS: u64 = 5 * 60;
/// The longest direct or group chat message, in characters (vanilla chat's
/// limit).
pub const MAX_DM_CHARS: usize = 256;
/// The most messages one [`ServerMessage::DirectHistory`] page carries.
pub const DM_HISTORY_PAGE: usize = 50;
/// Maximum members in one group chat (including the creator).
pub const MAX_GROUP_MEMBERS: usize = 10;
/// Maximum characters in a group chat's name.
pub const MAX_GROUP_NAME_CHARS: usize = 32;
/// Maximum group chats one player may belong to at once.
pub const MAX_GROUPS_PER_PLAYER: usize = 20;
/// The most messages one [`ServerMessage::GroupHistory`] page carries.
pub const GROUP_HISTORY_PAGE: usize = 50;
/// Wire prefix for end-to-end encrypted direct message envelopes
/// (`e2ee1:<base64url>`).
pub const E2EE_DM_PREFIX: &str = "e2ee1:";
/// Wire prefix for end-to-end encrypted group chat envelopes
/// (`e2eeg1:<base64url>`).
pub const E2EE_GROUP_PREFIX: &str = "e2eeg1:";
/// Maximum wire length (ASCII chars) for an encrypted direct message envelope.
pub const MAX_E2EE_DM_LEN: usize = 2400;
/// Maximum wire length (ASCII chars) for an encrypted group chat envelope (up
/// to 10 members).
pub const MAX_E2EE_GROUP_LEN: usize = 3600;
/// Maximum UUIDs requested in a single [`ClientMessage::RequestIdentityKeys`].
pub const MAX_KEY_REQUEST: usize = 200;

#[cfg(feature = "e2ee")]
pub mod e2ee;

/// A Minecraft profile id, hyphenated lowercase (`xxxxxxxx-xxxx-...`).
pub type PlayerId = String;
/// A shared world's id: 32 lowercase hex digits.
pub type RoomId = String;
/// A group chat's id: 32 lowercase hex digits.
pub type GroupId = String;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ChallengeRequest {
    pub uuid: PlayerId,
    pub username: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ChallengeResponse {
    /// The `serverId` to join Mojang's session server with.
    pub server_id: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct VerifyRequest {
    pub username: String,
    pub server_id: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct VerifyResponse {
    /// The bearer token for the WebSocket; the server keeps only its hash.
    pub token: String,
    pub uuid: PlayerId,
    /// Unix seconds; each use extends it by [`SESSION_TTL_SECS`].
    pub expires_at: u64,
}

/// Who sees what of a player, enforced by the server: hidden fields are
/// never sent to friends.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Privacy {
    /// Friends always see `Offline`.
    None,
    /// Friends see `Online`, without what the player is doing.
    Limited,
    /// Friends see `Online` and the activity.
    #[default]
    All,
}

impl Privacy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Limited => "limited",
            Self::All => "all",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "none" => Some(Self::None),
            "limited" => Some(Self::Limited),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Offline,
    Online,
}

/// What a player is doing, as a friend with [`Privacy::All`] sees it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Activity {
    Menus,
    Singleplayer,
    Multiplayer {
        server_name: String,
        /// None when the address is private (see [`is_private_address`]).
        server_addr: Option<String>,
        joinable: bool,
    },
    HostedWorld {
        room_id: RoomId,
        world_name: String,
        players: u8,
        max_players: u8,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Friend {
    pub uuid: PlayerId,
    pub username: String,
    pub status: Status,
    pub activity: Option<Activity>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub uuid: PlayerId,
    pub username: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InviteTarget {
    Server { addr: String, name: String },
    RelayRoom { room_id: RoomId, world_name: String },
}

/// One direct message between two friends.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DirectMessage {
    /// The server's id: increasing per conversation, so history pages and
    /// read marks can name a point in it.
    pub id: u64,
    pub from_uuid: PlayerId,
    pub to_uuid: PlayerId,
    /// At most [`MAX_DM_CHARS`] characters, no control characters or `§`.
    pub text: String,
    /// Unix milliseconds, as the server received it.
    pub sent_at: u64,
}

/// Unread messages from one friend, as a snapshot of where they stand.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct UnreadCount {
    pub from_uuid: PlayerId,
    pub count: u32,
}

/// Metadata and member roster for a group chat (at most [`MAX_GROUP_MEMBERS`]
/// players).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GroupInfo {
    pub id: GroupId,
    pub name: String,
    pub owner_uuid: PlayerId,
    pub members: Vec<Player>,
    /// Unix milliseconds when the group was created.
    pub created_at: u64,
}

/// One message in a group chat.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GroupMessage {
    /// Server-assigned strictly increasing message id.
    pub id: u64,
    pub group_id: GroupId,
    pub from_uuid: PlayerId,
    pub from_name: String,
    /// At most [`MAX_DM_CHARS`] characters, no control characters or `§`.
    pub text: String,
    /// Unix milliseconds, as the server received it.
    pub sent_at: u64,
}

/// Unread messages in one group chat.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GroupUnreadCount {
    pub group_id: GroupId,
    pub count: u32,
}

/// A player's public X25519 identity key (64 lowercase hex characters = 32
/// bytes) used for end-to-end encrypted DMs and group chats.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PlayerKey {
    pub uuid: PlayerId,
    pub public_key: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RoomAccess {
    InviteOnly,
    FriendsOnly,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type")]
pub enum ClientMessage {
    SetPresence {
        privacy: Privacy,
        activity: Option<Activity>,
    },
    SendFriendRequest {
        username: String,
    },
    AcceptRequest {
        uuid: PlayerId,
    },
    DeclineRequest {
        uuid: PlayerId,
    },
    CancelRequest {
        uuid: PlayerId,
    },
    RemoveFriend {
        uuid: PlayerId,
    },
    Block {
        uuid: PlayerId,
    },
    Unblock {
        uuid: PlayerId,
    },
    SendInvite {
        to_uuid: PlayerId,
        target: InviteTarget,
    },
    CreateRelayRoom {
        world_name: String,
        max_players: u8,
        access: RoomAccess,
    },
    CloseRelayRoom {
        room_id: RoomId,
    },
    RequestRelayJoin {
        room_id: RoomId,
    },
    /// A direct message to a friend. The server answers the sender with
    /// [`ServerMessage::DirectMessageSent`] (or
    /// [`ServerMessage::DirectMessageRejected`]) carrying `nonce`, and the
    /// friend's sessions with [`ServerMessage::DirectMessageReceived`].
    SendDirectMessage {
        to_uuid: PlayerId,
        text: String,
        /// The sender's own number for this message, echoed back.
        nonce: u32,
    },
    /// The page of history with a friend before message id `before` (the
    /// newest page when None).
    RequestDirectHistory {
        with_uuid: PlayerId,
        before: Option<u64>,
    },
    /// Everything from `with_uuid` up to message `up_to` was read, so the
    /// player's other sessions and the next snapshot stop counting it.
    MarkDirectRead {
        with_uuid: PlayerId,
        up_to: u64,
    },
    /// Asks for [`ServerMessage::UnreadCounts`] (on connect, say).
    RequestUnreadCounts,
    /// Creates a group chat with `member_uuids` (creator + friends, max
    /// [`MAX_GROUP_MEMBERS`]).
    CreateGroup {
        name: String,
        member_uuids: Vec<PlayerId>,
    },
    /// Adds a friend to an existing group chat (fails with
    /// [`ErrorCode::GroupFull`] at 10 members).
    AddGroupMember {
        group_id: GroupId,
        uuid: PlayerId,
    },
    /// Leaves a group chat; ownership transfers if the owner leaves, or
    /// dissolves if empty.
    LeaveGroup {
        group_id: GroupId,
    },
    /// Owner removes a member from a group chat.
    KickGroupMember {
        group_id: GroupId,
        uuid: PlayerId,
    },
    /// Owner renames a group chat.
    RenameGroup {
        group_id: GroupId,
        name: String,
    },
    /// Asks for [`ServerMessage::GroupList`].
    RequestGroups,
    /// Sends a message to a group chat; echoed with `nonce` via
    /// [`ServerMessage::GroupMessageSent`]
    /// or [`ServerMessage::GroupMessageRejected`].
    SendGroupMessage {
        group_id: GroupId,
        text: String,
        nonce: u32,
    },
    /// Fetches a page of group chat history before message `before` (newest
    /// page when None).
    RequestGroupHistory {
        group_id: GroupId,
        before: Option<u64>,
    },
    /// Marks group messages up to `up_to` as read.
    MarkGroupRead {
        group_id: GroupId,
        up_to: u64,
    },
    /// Asks for [`ServerMessage::GroupUnreadCounts`].
    RequestGroupUnreadCounts,
    /// Publishes this player's public X25519 identity key (64 lowercase hex
    /// chars).
    SetIdentityKey {
        public_key: String,
    },
    /// Asks for the public X25519 identity keys of the given players (friends
    /// or group members).
    RequestIdentityKeys {
        uuids: Vec<PlayerId>,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadMessage,
    UnknownPlayer,
    NotFriends,
    AlreadyFriends,
    Blocked,
    TooManyFriends,
    RateLimited,
    PrivateAddress,
    Unavailable,
    RoomFull,
    GroupFull,
    NotInGroup,
    TooManyGroups,
    Internal,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type")]
pub enum ServerMessage {
    /// The whole picture, on connect and after a change to the lists.
    Snapshot {
        friends: Vec<Friend>,
        incoming: Vec<Player>,
        outgoing: Vec<Player>,
        blocked: Vec<Player>,
    },
    PresenceUpdate {
        uuid: PlayerId,
        status: Status,
        activity: Option<Activity>,
    },
    RequestReceived {
        from_uuid: PlayerId,
        username: String,
    },
    FriendRemoved {
        uuid: PlayerId,
    },
    InviteReceived {
        invite_id: String,
        from_uuid: PlayerId,
        from_name: String,
        target: InviteTarget,
        expires_at: u64,
    },
    RelayRoomReady {
        room_id: RoomId,
        relay_addr: String,
        ticket: SignedTicket,
    },
    RelayJoinReady {
        room_id: RoomId,
        relay_addr: String,
        ticket: SignedTicket,
    },
    Error {
        code: ErrorCode,
        message: String,
    },
    /// A friend's direct message to us.
    DirectMessageReceived {
        message: DirectMessage,
        from_name: String,
    },
    /// Our direct message was stored and sent; also sent to our other
    /// sessions (with the nonce of the one that sent it).
    DirectMessageSent {
        message: DirectMessage,
        nonce: u32,
    },
    DirectMessageRejected {
        nonce: u32,
        code: ErrorCode,
        message: String,
    },
    /// A page of history with `with_uuid`, oldest first; `more` when older
    /// messages remain.
    DirectHistory {
        with_uuid: PlayerId,
        messages: Vec<DirectMessage>,
        more: bool,
    },
    /// Unread messages per friend: sent after the [`Snapshot`] on connect
    /// (only friends with unread messages), so the client never has to ask.
    ///
    /// [`Snapshot`]: ServerMessage::Snapshot
    UnreadCounts {
        unread: Vec<UnreadCount>,
    },
    /// All group chats the player currently belongs to.
    GroupList {
        groups: Vec<GroupInfo>,
    },
    /// Sent to every online member when a group is created, renamed, or its
    /// roster changes.
    GroupUpdated {
        group: GroupInfo,
    },
    /// Sent to a member who left, was kicked, or when a group dissolves.
    GroupRemoved {
        group_id: GroupId,
    },
    /// Another member's message in a group chat.
    GroupMessageReceived {
        message: GroupMessage,
    },
    /// Our group chat message was persisted and fanned out.
    GroupMessageSent {
        message: GroupMessage,
        nonce: u32,
    },
    GroupMessageRejected {
        group_id: GroupId,
        nonce: u32,
        code: ErrorCode,
        message: String,
    },
    /// A page of group chat history, oldest first; `more` when older messages
    /// remain.
    GroupHistory {
        group_id: GroupId,
        messages: Vec<GroupMessage>,
        more: bool,
    },
    GroupUnreadCounts {
        unread: Vec<GroupUnreadCount>,
    },
    /// Public X25519 identity keys for friends or requested group members.
    IdentityKeys {
        keys: Vec<PlayerKey>,
    },
    /// Broadcast to online friends when a player publishes or rotates their
    /// public X25519 identity key.
    IdentityKeyUpdated {
        uuid: PlayerId,
        public_key: String,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum RelayRole {
    Host { max_guests: u8 },
    Guest,
}

/// What a relay needs to let a connection in, signed by `eternal-friends`
/// (Ed25519) so a relay checks it without a database.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RelayTicket {
    pub room_id: RoomId,
    pub user_uuid: PlayerId,
    pub role: RelayRole,
    /// Unix seconds.
    pub expires_at: u64,
}

impl RelayTicket {
    /// The bytes the signature covers: a version line, then each field on
    /// its own line, so no serializer's choices can change them.
    pub fn signing_bytes(&self) -> Vec<u8> {
        let role = match self.role {
            RelayRole::Host { max_guests } => format!("host:{max_guests}"),
            RelayRole::Guest => "guest".to_owned(),
        };
        format!(
            "eternal-relay-ticket-v1\n{}\n{}\n{}\n{}",
            self.room_id, self.user_uuid, role, self.expires_at
        )
        .into_bytes()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SignedTicket {
    pub ticket: RelayTicket,
    /// The Ed25519 signature of [`RelayTicket::signing_bytes`], hex.
    pub signature: String,
}

/// Whether `addr` (`host`, `host:port` or `[v6]:port`) names this machine or
/// a private network, which friends must never be sent: loopback,
/// `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, link-local, unique-local
/// IPv6 and `localhost`. A host name that only resolves privately can't be
/// told apart here.
pub fn is_private_address(addr: &str) -> bool {
    let addr = addr.trim();
    let host = if let Some(rest) = addr.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else if addr.matches(':').count() == 1 {
        addr.split(':').next().unwrap_or(addr)
    } else {
        addr
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified()
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            let seg0 = ip.segments()[0];
            ip.is_loopback()
                || ip.is_unspecified()
                || (seg0 & 0xfe00) == 0xfc00
                || (seg0 & 0xffc0) == 0xfe80
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|v4| v4.is_loopback() || v4.is_private() || v4.is_link_local())
        }
        Err(_) => false,
    }
}

/// `xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx` (Mojang's form) to hyphenated
/// lowercase; anything else is returned lowercased as it was.
pub fn hyphenate_uuid(id: &str) -> String {
    let id = id.to_ascii_lowercase();
    if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!(
            "{}-{}-{}-{}-{}",
            &id[0..8],
            &id[8..12],
            &id[12..16],
            &id[16..20],
            &id[20..32]
        )
    } else {
        id
    }
}

/// Validates a 64-character lowercase hex X25519 public key (rejects all-zero).
pub fn is_valid_identity_key(s: &str) -> bool {
    s.len() == 64
        && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && s.bytes().any(|b| b != b'0')
}

fn is_valid_b64url(s: &str) -> bool {
    !s.is_empty()
        && s.len() % 4 != 1
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Zero-dependency envelope format validator for `e2ee1:<base64url>` DMs.
/// Enforced by `eternal-friends` so plaintext DMs are always rejected.
pub fn is_valid_e2ee_dm(s: &str) -> bool {
    if s.len() > MAX_E2EE_DM_LEN {
        return false;
    }
    let Some(b64) = s.strip_prefix(E2EE_DM_PREFIX) else {
        return false;
    };
    // Minimum decoded size: 1B version + 32B salt + 12B nonce + 1B pt + 16B tag
    // = 62B -> 83 b64 chars.
    b64.len() >= 83 && is_valid_b64url(b64)
}

/// Zero-dependency envelope format validator for `e2eeg1:<base64url>` group
/// messages. Enforced by `eternal-friends` so plaintext group messages are
/// always rejected.
pub fn is_valid_e2ee_group(s: &str) -> bool {
    if s.len() > MAX_E2EE_GROUP_LEN {
        return false;
    }
    let Some(b64) = s.strip_prefix(E2EE_GROUP_PREFIX) else {
        return false;
    };
    // Minimum decoded size: 1B ver + 32B salt + 12B nonce + 1B count + 64B slot
    // + 17B ct+tag = 127B -> 170 b64 chars.
    b64.len() >= 170 && is_valid_b64url(b64)
}

/// Signing and checking relay tickets (Ed25519), for the friends server and
/// the relays; the client only passes tickets on.
/// `eternal-relay`'s wire format.
///
/// A connection starts with a hello: a big-endian `u32` length, then a
/// [`SignedTicket`] as JSON. The relay answers one [`Status`] byte.
///
/// After `Ok`, a guest's connection carries its Minecraft stream as it is. The
/// host's carries every guest at once, as frames: a 9-byte header
/// ([`Header`]), then `len` bytes. The relay sends `OPEN` when a guest arrives
/// and `CLOSE` when it leaves; either side sends `DATA`, and the host may send
/// `CLOSE` to drop a guest. The host sends `PING` at least every
/// [`PING_SECS`], or the relay closes it.
pub mod relay {
    pub const OPEN: u8 = 1;
    pub const DATA: u8 = 2;
    pub const CLOSE: u8 = 3;
    pub const PING: u8 = 4;
    /// The largest `DATA` payload.
    pub const MAX_FRAME: u32 = 64 * 1024;
    /// The largest hello.
    pub const MAX_HELLO: u32 = 4 * 1024;
    pub const PING_SECS: u64 = 30;

    /// The relay's answer to a hello.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(u8)]
    pub enum Status {
        Ok = 0,
        /// Not signed by the friends server, expired, or already used.
        BadTicket = 1,
        /// No host is connected for the room.
        NoRoom = 2,
        RoomFull = 3,
        /// The room already has a host.
        RoomTaken = 4,
        /// The relay is at its limit.
        Busy = 5,
    }

    impl Status {
        pub fn from_byte(b: u8) -> Option<Self> {
            Some(match b {
                0 => Self::Ok,
                1 => Self::BadTicket,
                2 => Self::NoRoom,
                3 => Self::RoomFull,
                4 => Self::RoomTaken,
                5 => Self::Busy,
                _ => return None,
            })
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Header {
        pub kind: u8,
        pub stream: u32,
        pub len: u32,
    }

    impl Header {
        pub const SIZE: usize = 9;

        pub fn encode(self) -> [u8; Self::SIZE] {
            let mut b = [0u8; Self::SIZE];
            b[0] = self.kind;
            b[1..5].copy_from_slice(&self.stream.to_be_bytes());
            b[5..9].copy_from_slice(&self.len.to_be_bytes());
            b
        }

        pub fn decode(b: [u8; Self::SIZE]) -> Self {
            Self {
                kind: b[0],
                stream: u32::from_be_bytes([b[1], b[2], b[3], b[4]]),
                len: u32::from_be_bytes([b[5], b[6], b[7], b[8]]),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn headers_round_trip() {
            let h = Header {
                kind: DATA,
                stream: 0x0102_0304,
                len: 77,
            };
            assert_eq!(h.encode()[..5], [2, 1, 2, 3, 4]);
            assert_eq!(Header::decode(h.encode()), h);
            for b in 0..=5 {
                assert_eq!(Status::from_byte(b).map(|s| s as u8), Some(b));
            }
            assert_eq!(Status::from_byte(6), None);
        }
    }
}

#[cfg(feature = "sign")]
pub mod sign {
    use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};

    use super::{RelayTicket, SignedTicket};

    #[derive(Debug, PartialEq, Eq)]
    pub enum TicketError {
        BadSignature,
        Expired,
    }

    pub fn sign(key: &SigningKey, ticket: RelayTicket) -> SignedTicket {
        let signature = key.sign(&ticket.signing_bytes());
        SignedTicket {
            ticket,
            signature: hex(&signature.to_bytes()),
        }
    }

    /// The ticket, when `key` signed it and it hasn't expired at `now` (Unix
    /// seconds).
    pub fn verify<'a>(
        key: &VerifyingKey,
        signed: &'a SignedTicket,
        now: u64,
    ) -> Result<&'a RelayTicket, TicketError> {
        let bytes: [u8; 64] = unhex(&signed.signature)
            .and_then(|b| b.try_into().ok())
            .ok_or(TicketError::BadSignature)?;
        key.verify(
            &signed.ticket.signing_bytes(),
            &Signature::from_bytes(&bytes),
        )
        .map_err(|_| TicketError::BadSignature)?;
        if signed.ticket.expires_at <= now {
            return Err(TicketError::Expired);
        }
        Ok(&signed.ticket)
    }

    pub fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn unhex(s: &str) -> Option<Vec<u8>> {
        if s.len() % 2 != 0 {
            return None;
        }
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
            .collect()
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::RelayRole;

        #[test]
        fn a_signed_ticket_verifies_until_it_expires() {
            let key = SigningKey::from_bytes(&[7; 32]);
            let t = RelayTicket {
                room_id: "r".into(),
                user_uuid: "u".into(),
                role: RelayRole::Host { max_guests: 8 },
                expires_at: 100,
            };
            let signed = sign(&key, t.clone());
            assert_eq!(verify(&key.verifying_key(), &signed, 99), Ok(&t));
            assert_eq!(
                verify(&key.verifying_key(), &signed, 100),
                Err(TicketError::Expired)
            );
            let mut forged = signed.clone();
            forged.ticket.role = RelayRole::Host { max_guests: 9 };
            assert_eq!(
                verify(&key.verifying_key(), &forged, 0),
                Err(TicketError::BadSignature)
            );
            let other = SigningKey::from_bytes(&[8; 32]);
            assert_eq!(
                verify(&other.verifying_key(), &signed, 0),
                Err(TicketError::BadSignature)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: Serialize + for<'a> Deserialize<'a> + PartialEq + std::fmt::Debug>(v: T) {
        let json = serde_json::to_string(&v).unwrap();
        assert_eq!(serde_json::from_str::<T>(&json).unwrap(), v, "{json}");
    }

    #[test]
    fn messages_round_trip() {
        round_trip(ClientMessage::SetPresence {
            privacy: Privacy::Limited,
            activity: Some(Activity::Multiplayer {
                server_name: "Example".into(),
                server_addr: Some("play.example.net".into()),
                joinable: true,
            }),
        });
        round_trip(ClientMessage::SendInvite {
            to_uuid: "a".into(),
            target: InviteTarget::RelayRoom {
                room_id: "r".into(),
                world_name: "W".into(),
            },
        });
        round_trip(ServerMessage::Snapshot {
            friends: vec![Friend {
                uuid: "a".into(),
                username: "Tester".into(),
                status: Status::Online,
                activity: Some(Activity::Singleplayer),
            }],
            incoming: vec![],
            outgoing: vec![Player {
                uuid: "b".into(),
                username: "B".into(),
            }],
            blocked: vec![],
        });
        round_trip(ServerMessage::RelayJoinReady {
            room_id: "r".into(),
            relay_addr: "relay.example.net:443".into(),
            ticket: SignedTicket {
                ticket: RelayTicket {
                    room_id: "r".into(),
                    user_uuid: "a".into(),
                    role: RelayRole::Host { max_guests: 8 },
                    expires_at: 1,
                },
                signature: "00".into(),
            },
        });
        let dm = DirectMessage {
            id: 7,
            from_uuid: "a".into(),
            to_uuid: "b".into(),
            text: "hi".into(),
            sent_at: 1,
        };
        round_trip(ClientMessage::SendDirectMessage {
            to_uuid: "b".into(),
            text: "hi".into(),
            nonce: 3,
        });
        round_trip(ClientMessage::RequestDirectHistory {
            with_uuid: "b".into(),
            before: Some(7),
        });
        round_trip(ClientMessage::MarkDirectRead {
            with_uuid: "b".into(),
            up_to: 7,
        });
        round_trip(ClientMessage::RequestUnreadCounts);
        round_trip(ServerMessage::DirectMessageReceived {
            message: dm.clone(),
            from_name: "Alex".into(),
        });
        round_trip(ServerMessage::DirectMessageSent {
            message: dm.clone(),
            nonce: 3,
        });
        round_trip(ServerMessage::DirectMessageRejected {
            nonce: 3,
            code: ErrorCode::NotFriends,
            message: "x".into(),
        });
        round_trip(ServerMessage::DirectHistory {
            with_uuid: "b".into(),
            messages: vec![dm],
            more: false,
        });
        round_trip(ServerMessage::UnreadCounts {
            unread: vec![UnreadCount {
                from_uuid: "a".into(),
                count: 2,
            }],
        });
        let group = GroupInfo {
            id: "0123456789abcdef0123456789abcdef".into(),
            name: "Squad".into(),
            owner_uuid: "a".into(),
            members: vec![Player {
                uuid: "a".into(),
                username: "Alex".into(),
            }],
            created_at: 10,
        };
        let gm = GroupMessage {
            id: 42,
            group_id: group.id.clone(),
            from_uuid: "a".into(),
            from_name: "Alex".into(),
            text: "gg".into(),
            sent_at: 20,
        };
        round_trip(ClientMessage::CreateGroup {
            name: "Squad".into(),
            member_uuids: vec!["b".into()],
        });
        round_trip(ClientMessage::AddGroupMember {
            group_id: group.id.clone(),
            uuid: "c".into(),
        });
        round_trip(ClientMessage::LeaveGroup {
            group_id: group.id.clone(),
        });
        round_trip(ClientMessage::KickGroupMember {
            group_id: group.id.clone(),
            uuid: "b".into(),
        });
        round_trip(ClientMessage::RenameGroup {
            group_id: group.id.clone(),
            name: "New Squad".into(),
        });
        round_trip(ClientMessage::RequestGroups);
        round_trip(ClientMessage::SendGroupMessage {
            group_id: group.id.clone(),
            text: "gg".into(),
            nonce: 5,
        });
        round_trip(ClientMessage::RequestGroupHistory {
            group_id: group.id.clone(),
            before: Some(42),
        });
        round_trip(ClientMessage::MarkGroupRead {
            group_id: group.id.clone(),
            up_to: 42,
        });
        round_trip(ClientMessage::RequestGroupUnreadCounts);
        round_trip(ServerMessage::GroupList {
            groups: vec![group.clone()],
        });
        round_trip(ServerMessage::GroupUpdated {
            group: group.clone(),
        });
        round_trip(ServerMessage::GroupRemoved {
            group_id: group.id.clone(),
        });
        round_trip(ServerMessage::GroupMessageReceived {
            message: gm.clone(),
        });
        round_trip(ServerMessage::GroupMessageSent {
            message: gm.clone(),
            nonce: 5,
        });
        round_trip(ServerMessage::GroupMessageRejected {
            group_id: group.id.clone(),
            nonce: 5,
            code: ErrorCode::GroupFull,
            message: "full".into(),
        });
        round_trip(ServerMessage::GroupHistory {
            group_id: group.id.clone(),
            messages: vec![gm],
            more: true,
        });
        round_trip(ServerMessage::GroupUnreadCounts {
            unread: vec![GroupUnreadCount {
                group_id: group.id,
                count: 3,
            }],
        });
        round_trip(ServerMessage::Error {
            code: ErrorCode::RateLimited,
            message: "x".into(),
        });
    }

    #[test]
    fn wire_shape_is_tagged() {
        let json = serde_json::to_string(&ClientMessage::Block { uuid: "a".into() }).unwrap();
        assert_eq!(json, r#"{"type":"Block","uuid":"a"}"#);
        let json = serde_json::to_string(&Privacy::None).unwrap();
        assert_eq!(json, r#""none""#);
    }

    #[test]
    fn private_addresses() {
        for a in [
            "127.0.0.1",
            "127.0.0.1:25565",
            "10.1.2.3",
            "172.16.0.1:25565",
            "172.31.255.255",
            "192.168.1.20:1234",
            "169.254.0.1",
            "localhost",
            "LOCALHOST:25565",
            "[::1]:25565",
            "::1",
            "fd00::1",
            "fe80::1",
            "0.0.0.0",
        ] {
            assert!(is_private_address(a), "{a}");
        }
        for a in [
            "play.example.net",
            "8.8.8.8:25565",
            "172.32.0.1",
            "[2001:db8::1]:25565",
        ] {
            assert!(!is_private_address(a), "{a}");
        }
    }

    #[test]
    fn ticket_bytes_name_every_field() {
        let t = RelayTicket {
            room_id: "r1".into(),
            user_uuid: "u1".into(),
            role: RelayRole::Guest,
            expires_at: 42,
        };
        assert_eq!(
            t.signing_bytes(),
            b"eternal-relay-ticket-v1\nr1\nu1\nguest\n42"
        );
    }

    #[test]
    fn uuids_hyphenate() {
        assert_eq!(
            hyphenate_uuid("0123456789ABCDEF0123456789abcdef"),
            "01234567-89ab-cdef-0123-456789abcdef"
        );
        assert_eq!(hyphenate_uuid("not-a-uuid"), "not-a-uuid");
    }
}
