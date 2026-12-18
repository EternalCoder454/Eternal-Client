//! Eternal: what vanilla 26.4's friends features carry, and no more.
//!
//! Vanilla's presence is only a status word (`ONLINE`, `PLAYING_OFFLINE`,
//! `PLAYING_SERVER`, `PLAYING_REALMS`, `PLAYING_HOSTED_SERVER`, `OFFLINE`)
//! posted to `api.minecraftservices.com/presence`; it carries no address.
//! A world "hosted" for friends is a LAN world, found by the multicast beacon.
//! 26.4 ships no invite, ask-to-join or relay: its lang file has the strings
//! but nothing calls them. So friends reach a world through its LAN beacon,
//! or through an invite code made here, which names the host's address and
//! port and which Direct Connection accepts.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Vanilla's `PresenceSharing` (Online Options > Visibility).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresenceSharing {
    /// Friends always see you offline.
    None,
    /// Friends see that you are online, not what you play.
    Limited,
    /// Friends see what you play.
    #[default]
    All,
}

impl PresenceSharing {
    /// Vanilla's `options.sharePresence.*` names.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Hidden",
            Self::Limited => "Limited",
            Self::All => "Full",
        }
    }

    /// The Online Options button's next value.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Limited,
            Self::Limited => Self::None,
            Self::None => Self::All,
        }
    }
}

/// What the player is doing, for [`presence_status`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// In a singleplayer world.
    pub singleplayer: bool,
    /// ...which is open to LAN.
    pub lan_open: bool,
    /// On a multiplayer server (not a Realm; this client has none).
    pub on_server: bool,
}

/// The status word to post. Vanilla `PresenceHandler.getPublicPresenceStatus`.
#[must_use]
pub const fn presence_status(sharing: PresenceSharing, activity: Activity) -> &'static str {
    match sharing {
        PresenceSharing::None => "OFFLINE",
        PresenceSharing::Limited => "ONLINE",
        PresenceSharing::All => {
            if activity.singleplayer {
                if activity.lan_open {
                    "PLAYING_HOSTED_SERVER"
                } else {
                    "PLAYING_OFFLINE"
                }
            } else if activity.on_server {
                "PLAYING_SERVER"
            } else {
                "ONLINE"
            }
        }
    }
}

/// Vanilla's `MIN_PRESENCE_POST_INTERVAL` and `BACKUP_POLL_INTERVAL`.
const MIN_POST_INTERVAL: Duration = Duration::from_secs(5);
const REPOST_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Decides when the status is posted again: when it changed (at most every
/// five seconds), and every five minutes otherwise.
#[derive(Default)]
pub struct PresencePoster {
    last: Option<(Instant, &'static str)>,
}

impl PresencePoster {
    /// Whether to post `status` now; counts as posted if so.
    pub fn due(&mut self, status: &'static str, now: Instant) -> bool {
        let post = match self.last {
            None => true,
            Some((at, last)) => {
                let since = now.saturating_duration_since(at);
                since >= MIN_POST_INTERVAL && (last != status || since >= REPOST_INTERVAL)
            }
        };
        if post {
            self.last = Some((now, status));
        }
        post
    }
}

static POSTED: Mutex<&'static str> = Mutex::new("ONLINE");

/// The status the friends refresh posts alongside its read.
#[must_use]
pub fn posted_status() -> &'static str {
    *POSTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn set_posted_status(status: &'static str) {
    *POSTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = status;
}

/// Open to LAN, as the pause menu and the app loop share it.
static LAN_REQUEST: AtomicBool = AtomicBool::new(false);
static LAN_PORT: AtomicU16 = AtomicU16::new(0);
static FRIENDS_REQUEST: AtomicBool = AtomicBool::new(false);

/// The pause menu's Open to LAN button.
pub fn request_lan_toggle() {
    LAN_REQUEST.store(true, Ordering::Relaxed);
}

#[must_use]
pub fn take_lan_toggle() -> bool {
    LAN_REQUEST.swap(false, Ordering::Relaxed)
}

/// The port the world is open on, or 0.
#[must_use]
pub fn lan_port() -> u16 {
    LAN_PORT.load(Ordering::Relaxed)
}

pub fn set_lan_port(port: u16) {
    LAN_PORT.store(port, Ordering::Relaxed);
}

/// Eternal: the pause menu's Share to Friends button (`friends::sharing`).
static SHARE_REQUEST: AtomicBool = AtomicBool::new(false);
/// The loopback port of the world's own server (Fabric, Paper, Pumpkin), or
/// 0 when the world isn't on one.
static LOCAL_WORLD_PORT: AtomicU16 = AtomicU16::new(0);

pub fn request_share_toggle() {
    SHARE_REQUEST.store(true, Ordering::Relaxed);
}

#[must_use]
pub fn take_share_toggle() -> bool {
    SHARE_REQUEST.swap(false, Ordering::Relaxed)
}

/// Eternal: in a world, so the Friends screen's Join waits for leaving it.
static IN_WORLD: AtomicBool = AtomicBool::new(false);

pub fn set_in_world(in_world: bool) {
    IN_WORLD.store(in_world, Ordering::Relaxed);
}

#[must_use]
pub fn in_world() -> bool {
    IN_WORLD.load(Ordering::Relaxed)
}

#[must_use]
pub fn local_world_port() -> u16 {
    LOCAL_WORLD_PORT.load(Ordering::Relaxed)
}

pub fn set_local_world_port(port: u16) {
    LOCAL_WORLD_PORT.store(port, Ordering::Relaxed);
}

/// The Friends key was pressed in game.
pub fn request_friends() {
    FRIENDS_REQUEST.store(true, Ordering::Relaxed);
}

#[must_use]
pub fn take_friends_request() -> bool {
    FRIENDS_REQUEST.swap(false, Ordering::Relaxed)
}

// ---- Invite codes ---------------------------------------------------------

/// Crockford's base 32: no I, L, O or U, so a code read aloud survives.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const PREFIX: &str = "EC";

fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x07
            };
        }
    }
    crc
}

/// An invite code for `address`: `EC-` and 13 characters in groups, for
/// example `EC-1A2B3-C4D5E-F6G`. Holds the IPv4 address, the port and a
/// check byte, so a mistyped code is refused rather than dialled.
#[must_use]
pub fn encode_invite(address: SocketAddrV4) -> String {
    let mut bytes = [0u8; 7];
    bytes[..4].copy_from_slice(&address.ip().octets());
    bytes[4..6].copy_from_slice(&address.port().to_be_bytes());
    bytes[6] = crc8(&bytes[..6]);
    let mut value = bytes.iter().fold(0u64, |acc, &b| (acc << 8) | u64::from(b));
    // 56 bits is 12 groups of five bits, the first holding the top one.
    let mut digits = [0u8; 12];
    for digit in digits.iter_mut().rev() {
        *digit = ALPHABET[(value & 31) as usize];
        value >>= 5;
    }
    let text: String = digits.iter().map(|&d| d as char).collect();
    format!("{PREFIX}-{}-{}-{}", &text[..4], &text[4..8], &text[8..])
}

/// Reads an invite code, forgiving case, spaces, dashes and the look-alikes
/// O for 0 and I or L for 1.
#[must_use]
pub fn decode_invite(code: &str) -> Option<SocketAddrV4> {
    let upper = code.trim().to_ascii_uppercase();
    let body = upper.strip_prefix(PREFIX)?;
    let mut value = 0u64;
    let mut count = 0;
    for c in body.chars().filter(|c| !matches!(c, '-' | ' ' | '_')) {
        let c = match c {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        };
        let index = ALPHABET.iter().position(|&a| a as char == c)?;
        value = (value << 5) | index as u64;
        count += 1;
    }
    if count != 12 || value >> 56 != 0 {
        return None;
    }
    let bytes = value.to_be_bytes();
    let bytes = &bytes[1..];
    if crc8(&bytes[..6]) != bytes[6] {
        return None;
    }
    let port = u16::from_be_bytes([bytes[4], bytes[5]]);
    (port != 0)
        .then(|| SocketAddrV4::new(Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]), port))
}

/// Direct Connection's address box: an invite code becomes `ip:port`, and
/// anything else is left alone.
#[must_use]
pub fn resolve_address(text: &str) -> String {
    decode_invite(text).map_or_else(|| text.to_owned(), |address| address.to_string())
}

/// This machine's address on the network the default route uses, found by
/// asking the OS which interface would reach the LAN multicast group; nothing
/// is sent.
#[must_use]
pub fn local_ipv4() -> Option<Ipv4Addr> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(224, 0, 2, 60), 4445)).ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(address) if !address.ip().is_unspecified() => Some(*address.ip()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_follows_the_setting_and_the_activity() {
        let hosting = Activity {
            singleplayer: true,
            lan_open: true,
            on_server: false,
        };
        let solo = Activity {
            lan_open: false,
            ..hosting
        };
        let server = Activity {
            singleplayer: false,
            lan_open: false,
            on_server: true,
        };
        assert_eq!(
            presence_status(PresenceSharing::All, hosting),
            "PLAYING_HOSTED_SERVER"
        );
        assert_eq!(
            presence_status(PresenceSharing::All, solo),
            "PLAYING_OFFLINE"
        );
        assert_eq!(
            presence_status(PresenceSharing::All, server),
            "PLAYING_SERVER"
        );
        assert_eq!(
            presence_status(PresenceSharing::All, Activity::default()),
            "ONLINE"
        );
        // Limited hides what is played; None hides everything.
        assert_eq!(presence_status(PresenceSharing::Limited, hosting), "ONLINE");
        assert_eq!(presence_status(PresenceSharing::None, hosting), "OFFLINE");
    }

    #[test]
    fn what_we_post_is_what_the_friends_list_reads() {
        use crate::ui::friends::FriendStatus;
        for (word, status) in [
            ("PLAYING_HOSTED_SERVER", FriendStatus::PlayingHostedServer),
            ("PLAYING_OFFLINE", FriendStatus::PlayingOffline),
            ("PLAYING_SERVER", FriendStatus::PlayingServer),
            ("ONLINE", FriendStatus::Online),
            ("OFFLINE", FriendStatus::Offline),
        ] {
            assert_eq!(FriendStatus::from_presence(word), status);
        }
    }

    #[test]
    fn presence_posts_on_change_and_not_faster_than_vanilla() {
        let mut poster = PresencePoster::default();
        let t0 = Instant::now();
        assert!(poster.due("ONLINE", t0));
        assert!(!poster.due("ONLINE", t0 + Duration::from_secs(10)));
        // A change waits out the five seconds.
        assert!(!poster.due("PLAYING_OFFLINE", t0 + Duration::from_secs(2)));
        assert!(poster.due("PLAYING_OFFLINE", t0 + Duration::from_secs(6)));
        // The same status is posted again after five minutes.
        assert!(!poster.due("PLAYING_OFFLINE", t0 + Duration::from_secs(200)));
        assert!(poster.due("PLAYING_OFFLINE", t0 + Duration::from_secs(400)));
    }

    #[test]
    fn sharing_cycles_through_all_three() {
        let mut s = PresenceSharing::All;
        let mut seen = vec![s];
        for _ in 0..3 {
            s = s.next();
            seen.push(s);
        }
        assert_eq!(seen[3], PresenceSharing::All);
        assert_ne!(seen[1], seen[2]);
    }

    #[test]
    fn invite_codes_round_trip() {
        for address in [
            SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 23), 25565),
            SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, 1), 1024),
            SocketAddrV4::new(Ipv4Addr::new(255, 255, 255, 254), 65535),
        ] {
            let code = encode_invite(address);
            assert!(code.starts_with("EC-"), "{code}");
            assert_eq!(code.len(), 17, "{code}");
            assert_eq!(decode_invite(&code), Some(address));
            // Case, spacing and look-alikes are forgiven.
            let sloppy = code.to_lowercase().replace('-', " ").replace('0', "o");
            assert_eq!(decode_invite(&sloppy), Some(address), "{sloppy}");
        }
    }

    #[test]
    fn mistyped_invite_codes_are_refused() {
        let code = encode_invite(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 23), 25565));
        let mut chars: Vec<char> = code.chars().collect();
        // Change one digit.
        let i = chars.len() - 2;
        chars[i] = if chars[i] == '2' { '3' } else { '2' };
        let wrong: String = chars.into_iter().collect();
        assert_eq!(decode_invite(&wrong), None);
        assert_eq!(decode_invite("EC-123"), None);
        assert_eq!(decode_invite("play.example.com:25565"), None);
        assert_eq!(decode_invite(""), None);
    }

    #[test]
    fn direct_connection_takes_codes_and_addresses() {
        let address = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 23), 25565);
        assert_eq!(
            resolve_address(&encode_invite(address)),
            "192.168.1.23:25565"
        );
        assert_eq!(resolve_address("mc.example.com"), "mc.example.com");
    }
}
