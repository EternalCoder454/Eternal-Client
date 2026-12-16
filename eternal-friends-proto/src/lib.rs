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

/// A Minecraft profile id, hyphenated lowercase (`xxxxxxxx-xxxx-...`).
pub type PlayerId = String;
/// A shared world's id: 32 lowercase hex digits.
pub type RoomId = String;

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

/// Signing and checking relay tickets (Ed25519), for the friends server and
/// the relays; the client only passes tickets on.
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
