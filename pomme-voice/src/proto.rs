//! SVC wire formats: the plugin-channel messages (`voicechat:*`) and the
//! datagrams. Integers are big-endian; strings and byte arrays are prefixed
//! with a Minecraft VarInt length; UUIDs are two big-endian longs.

use uuid::Uuid;

use crate::crypto::{self, SECRET_LEN};
use crate::opus::Codec;

/// SVC's `COMPATIBILITY_VERSION` for 2.6.x on Minecraft 26.x, which the
/// integrated server's host speaks.
pub const COMPATIBILITY_VERSION: i32 = 20;
/// Eternal: SVC 2.7 (26.4 builds from late 2026) speaks 21: the secret
/// carries a connection id, the authentication ack a nonce the connection
/// check echoes, and the client state has its own channel. The client asks
/// for 21 first and falls back to 20.
pub const COMPATIBILITY_VERSION_LATEST: i32 = 21;
pub const NONCE_LEN: usize = 16;
pub const MAGIC: u8 = 0xFF;
pub const MAX_OPUS_PAYLOAD: usize = 1275;

pub mod channel {
    pub const REQUEST_SECRET: &str = "voicechat:request_secret";
    pub const SECRET: &str = "voicechat:secret";
    pub const STATE: &str = "voicechat:state";
    pub const STATES: &str = "voicechat:states";
    pub const REMOVE_STATE: &str = "voicechat:remove_state";
    pub const UPDATE_STATE: &str = "voicechat:update_state";
    /// Version 21's replacement for `update_state`: muted, then disabled.
    pub const CLIENT_STATE: &str = "voicechat:client_state";
    pub const ADD_GROUP: &str = "voicechat:add_group";
    pub const REMOVE_GROUP: &str = "voicechat:remove_group";
    pub const JOINED_GROUP: &str = "voicechat:joined_group";
    pub const SET_GROUP: &str = "voicechat:set_group";
    pub const LEAVE_GROUP: &str = "voicechat:leave_group";
    pub const CREATE_GROUP: &str = "voicechat:create_group";
    pub const ADD_CATEGORY: &str = "voicechat:add_category";
    pub const REMOVE_CATEGORY: &str = "voicechat:remove_category";
    /// Channels the client registers with `minecraft:register`, so servers
    /// that gate plugin messages on registration (Bukkit) deliver them.
    pub const REGISTER: &[&str] = &[
        SECRET,
        STATE,
        STATES,
        REMOVE_STATE,
        ADD_GROUP,
        REMOVE_GROUP,
        JOINED_GROUP,
        ADD_CATEGORY,
        REMOVE_CATEGORY,
    ];
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("truncated")]
    Truncated,
    #[error("invalid {0}")]
    Invalid(&'static str),
}

type Res<T> = Result<T, DecodeError>;

pub struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Self { b }
    }

    pub fn remaining(&self) -> usize {
        self.b.len()
    }

    pub fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        if self.b.len() < n {
            return Err(DecodeError::Truncated);
        }
        let (head, tail) = self.b.split_at(n);
        self.b = tail;
        Ok(head)
    }

    fn arr<const N: usize>(&mut self) -> Res<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("length checked"))
    }

    pub fn u8(&mut self) -> Res<u8> {
        Ok(self.arr::<1>()?[0])
    }
    pub fn bool(&mut self) -> Res<bool> {
        Ok(self.u8()? != 0)
    }
    pub fn i16(&mut self) -> Res<i16> {
        Ok(i16::from_be_bytes(self.arr()?))
    }
    pub fn i32(&mut self) -> Res<i32> {
        Ok(i32::from_be_bytes(self.arr()?))
    }
    pub fn i64(&mut self) -> Res<i64> {
        Ok(i64::from_be_bytes(self.arr()?))
    }
    pub fn f32(&mut self) -> Res<f32> {
        Ok(f32::from_be_bytes(self.arr()?))
    }
    pub fn f64(&mut self) -> Res<f64> {
        Ok(f64::from_be_bytes(self.arr()?))
    }
    pub fn uuid(&mut self) -> Res<Uuid> {
        Ok(Uuid::from_bytes(self.arr()?))
    }

    pub fn varint(&mut self) -> Res<u32> {
        let mut v = 0u32;
        for shift in 0..5 {
            let byte = self.u8()?;
            v |= u32::from(byte & 0x7F) << (shift * 7);
            if byte & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(DecodeError::Invalid("varint"))
    }

    pub fn bytes(&mut self, max: usize) -> Res<Vec<u8>> {
        let n = self.varint()? as usize;
        if n > max {
            return Err(DecodeError::Invalid("array length"));
        }
        Ok(self.take(n)?.to_vec())
    }

    pub fn utf(&mut self, max: usize) -> Res<String> {
        let raw = self.bytes(max * 4)?;
        let s = String::from_utf8(raw).map_err(|_| DecodeError::Invalid("utf8"))?;
        Ok(s)
    }
}

pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn new() -> Self {
        Self(Vec::new())
    }
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    pub fn bool(&mut self, v: bool) -> &mut Self {
        self.u8(u8::from(v))
    }
    pub fn i16(&mut self, v: i16) -> &mut Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    pub fn i64(&mut self, v: i64) -> &mut Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    pub fn f64(&mut self, v: f64) -> &mut Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    pub fn uuid(&mut self, v: Uuid) -> &mut Self {
        self.0.extend(v.as_bytes());
        self
    }
    pub fn varint(&mut self, mut v: u32) -> &mut Self {
        loop {
            let low = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                self.0.push(low);
                return self;
            }
            self.0.push(low | 0x80);
        }
    }
    pub fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.varint(v.len() as u32);
        self.0.extend_from_slice(v);
        self
    }
    pub fn utf(&mut self, v: &str) -> &mut Self {
        self.bytes(v.as_bytes())
    }
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

// ---- plugin-channel messages -------------------------------------------

/// `voicechat:request_secret` (client to server).
pub fn encode_request_secret(version: i32) -> Vec<u8> {
    Writer::new().i32(version).0.clone()
}

pub fn decode_request_secret(b: &[u8]) -> Res<i32> {
    Reader::new(b).i32()
}

/// `voicechat:secret` (server to client): what the client needs to open the
/// UDP session.
#[derive(Clone, Debug, PartialEq)]
pub struct SecretMsg {
    pub secret: [u8; SECRET_LEN],
    /// Version 21 and later.
    pub connection_id: Option<Uuid>,
    pub server_port: i32,
    pub player: Uuid,
    pub codec: Codec,
    pub mtu: i32,
    pub distance: f64,
    pub keep_alive_ms: i32,
    pub groups_enabled: bool,
    /// Empty: use the address the game connection went to.
    pub voice_host: String,
    pub allow_recording: bool,
}

impl SecretMsg {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.0.extend_from_slice(&self.secret);
        if let Some(id) = self.connection_id {
            w.uuid(id);
        }
        w.i32(self.server_port)
            .uuid(self.player)
            .u8(self.codec.to_byte())
            .i32(self.mtu)
            .f64(self.distance)
            .i32(self.keep_alive_ms)
            .bool(self.groups_enabled)
            .utf(&self.voice_host)
            .bool(self.allow_recording);
        w.0
    }

    /// Version 20's layout.
    pub fn decode(b: &[u8]) -> Res<Self> {
        Self::decode_for(b, COMPATIBILITY_VERSION)
    }

    /// The layout of compatibility `version`, the one the client asked for
    /// (a server only answers a request of its own version).
    pub fn decode_for(b: &[u8], version: i32) -> Res<Self> {
        let mut r = Reader::new(b);
        Ok(Self {
            secret: r.take(SECRET_LEN)?.try_into().expect("length checked"),
            connection_id: if version >= 21 { Some(r.uuid()?) } else { None },
            server_port: r.i32()?,
            player: r.uuid()?,
            codec: Codec::from_byte(r.u8()?),
            mtu: r.i32()?,
            distance: r.f64()?,
            keep_alive_ms: r.i32()?,
            groups_enabled: r.bool()?,
            voice_host: r.utf(32767)?,
            allow_recording: r.bool()?,
        })
    }
}

/// One player's voice state, from `voicechat:state` or `voicechat:states`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerState {
    pub uuid: Uuid,
    pub name: String,
    pub muted: bool,
    pub force_muted: bool,
    pub disabled: bool,
    pub force_disabled: bool,
    pub disconnected: bool,
    pub group: Option<Uuid>,
}

impl PlayerState {
    pub fn new(uuid: Uuid, name: &str) -> Self {
        Self {
            uuid,
            name: name.to_owned(),
            muted: false,
            force_muted: false,
            disabled: false,
            force_disabled: false,
            disconnected: false,
            group: None,
        }
    }

    pub fn write(&self, w: &mut Writer) {
        let flags = u8::from(self.muted)
            | u8::from(self.force_muted) << 1
            | u8::from(self.disabled) << 2
            | u8::from(self.force_disabled) << 3
            | u8::from(self.disconnected) << 4
            | u8::from(self.group.is_some()) << 5;
        w.u8(flags).uuid(self.uuid).utf(&self.name);
        if let Some(g) = self.group {
            w.uuid(g);
        }
    }

    pub fn read(r: &mut Reader) -> Res<Self> {
        let f = r.u8()?;
        let uuid = r.uuid()?;
        let name = r.utf(256)?;
        let group = if f & 0b10_0000 != 0 {
            Some(r.uuid()?)
        } else {
            None
        };
        Ok(Self {
            uuid,
            name,
            muted: f & 1 != 0,
            force_muted: f & 0b10 != 0,
            disabled: f & 0b100 != 0,
            force_disabled: f & 0b1000 != 0,
            disconnected: f & 0b1_0000 != 0,
            group,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        self.write(&mut w);
        w.0
    }

    pub fn decode(b: &[u8]) -> Res<Self> {
        Self::read(&mut Reader::new(b))
    }
}

pub fn encode_states(states: &[PlayerState]) -> Vec<u8> {
    let mut w = Writer::new();
    w.i32(states.len() as i32);
    for s in states {
        s.write(&mut w);
    }
    w.0
}

pub fn decode_states(b: &[u8]) -> Res<Vec<PlayerState>> {
    let mut r = Reader::new(b);
    let n = r.i32()?;
    if !(0..=65_536).contains(&n) {
        return Err(DecodeError::Invalid("state count"));
    }
    (0..n).map(|_| PlayerState::read(&mut r)).collect()
}

/// `voicechat:update_state` (client to server): the "voice chat disabled"
/// (deafened) toggle.
pub fn encode_update_state(disabled: bool) -> Vec<u8> {
    Writer::new().bool(disabled).0.clone()
}

pub fn decode_update_state(b: &[u8]) -> Res<bool> {
    Reader::new(b).bool()
}

/// `voicechat:client_state` (client to server, version 21).
pub fn encode_client_state(muted: bool, disabled: bool) -> Vec<u8> {
    Writer::new().bool(muted).bool(disabled).0.clone()
}

/// A group from `voicechat:add_group`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub id: Uuid,
    pub name: String,
    pub has_password: bool,
    pub persistent: bool,
    pub hidden: bool,
    /// 0 normal, 1 open, 2 isolated.
    pub kind: i16,
}

impl Group {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.uuid(self.id)
            .utf(&self.name)
            .bool(self.has_password)
            .bool(self.persistent)
            .bool(self.hidden)
            .i16(self.kind);
        w.0
    }

    pub fn decode(b: &[u8]) -> Res<Self> {
        let mut r = Reader::new(b);
        Ok(Self {
            id: r.uuid()?,
            name: r.utf(256)?,
            has_password: r.bool()?,
            persistent: r.bool()?,
            hidden: r.bool()?,
            // Eternal: older servers end before the type.
            kind: if r.remaining() >= 2 { r.i16()? } else { 0 },
        })
    }
}

/// `voicechat:joined_group`: the group now joined (none: left), and
/// whether a password was wrong.
pub fn decode_joined_group(b: &[u8]) -> Res<(Option<Uuid>, bool)> {
    let mut r = Reader::new(b);
    let group = if r.bool()? { Some(r.uuid()?) } else { None };
    let wrong_password = r.remaining() > 0 && r.bool()?;
    Ok((group, wrong_password))
}

/// `voicechat:set_group` (client to server): join `group`.
pub fn encode_set_group(group: Uuid, password: Option<&str>) -> Vec<u8> {
    let mut w = Writer::new();
    w.uuid(group).bool(password.is_some());
    if let Some(p) = password {
        w.utf(p);
    }
    w.0
}

/// `voicechat:create_group` (client to server).
pub fn encode_create_group(name: &str, password: Option<&str>, kind: i16) -> Vec<u8> {
    let mut w = Writer::new();
    w.utf(name).bool(password.is_some());
    if let Some(p) = password {
        w.utf(p);
    }
    w.i16(kind);
    w.0
}

/// `voicechat:add_category`: the id and display name; the rest (translation
/// keys, description, icon) is skipped.
pub fn decode_add_category(b: &[u8]) -> Res<(String, String)> {
    let mut r = Reader::new(b);
    Ok((r.utf(16)?, r.utf(16)?))
}

/// `voicechat:remove_state`.
pub fn encode_remove_state(player: Uuid) -> Vec<u8> {
    player.as_bytes().to_vec()
}

pub fn decode_remove_state(b: &[u8]) -> Res<Uuid> {
    Reader::new(b).uuid()
}

// ---- datagrams ---------------------------------------------------------

/// A voice packet's inner (decrypted) form: a type byte, then the fields.
#[derive(Clone, Debug, PartialEq)]
pub enum Packet {
    Mic {
        data: Vec<u8>,
        seq: i64,
        whisper: bool,
    },
    PlayerSound {
        channel: Uuid,
        sender: Uuid,
        data: Vec<u8>,
        seq: i64,
        distance: f32,
        whisper: bool,
        category: Option<String>,
    },
    GroupSound {
        channel: Uuid,
        sender: Uuid,
        data: Vec<u8>,
        seq: i64,
        category: Option<String>,
    },
    LocationSound {
        channel: Uuid,
        sender: Uuid,
        location: [f64; 3],
        data: Vec<u8>,
        seq: i64,
        distance: f32,
        category: Option<String>,
    },
    Authenticate {
        player: Uuid,
        secret: [u8; SECRET_LEN],
    },
    /// Version 21 adds a nonce, echoed in the connection check.
    AuthenticateAck {
        nonce: Option<[u8; NONCE_LEN]>,
    },
    Ping {
        id: Uuid,
        timestamp: i64,
    },
    KeepAlive,
    /// Version 21: the player and the ack's nonce.
    ConnectionCheck {
        check: Option<(Uuid, [u8; NONCE_LEN])>,
    },
    ConnectionCheckAck,
}

const WHISPER: u8 = 0b01;
const HAS_CATEGORY: u8 = 0b10;

fn flags(whisper: bool, category: &Option<String>) -> u8 {
    (if whisper { WHISPER } else { 0 }) | if category.is_some() { HAS_CATEGORY } else { 0 }
}

impl Packet {
    pub fn type_byte(&self) -> u8 {
        match self {
            Self::Mic { .. } => 1,
            Self::PlayerSound { .. } => 2,
            Self::GroupSound { .. } => 3,
            Self::LocationSound { .. } => 4,
            Self::Authenticate { .. } => 5,
            Self::AuthenticateAck { .. } => 6,
            Self::Ping { .. } => 7,
            Self::KeepAlive => 8,
            Self::ConnectionCheck { .. } => 9,
            Self::ConnectionCheckAck => 10,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(self.type_byte());
        match self {
            Self::Mic { data, seq, whisper } => {
                w.bytes(data).i64(*seq).bool(*whisper);
            }
            Self::PlayerSound {
                channel,
                sender,
                data,
                seq,
                distance,
                whisper,
                category,
            } => {
                w.uuid(*channel)
                    .uuid(*sender)
                    .bytes(data)
                    .i64(*seq)
                    .f32(*distance)
                    .u8(flags(*whisper, category));
                if let Some(c) = category {
                    w.utf(c);
                }
            }
            Self::GroupSound {
                channel,
                sender,
                data,
                seq,
                category,
            } => {
                w.uuid(*channel)
                    .uuid(*sender)
                    .bytes(data)
                    .i64(*seq)
                    .u8(flags(false, category));
                if let Some(c) = category {
                    w.utf(c);
                }
            }
            Self::LocationSound {
                channel,
                sender,
                location,
                data,
                seq,
                distance,
                category,
            } => {
                w.uuid(*channel)
                    .uuid(*sender)
                    .f64(location[0])
                    .f64(location[1])
                    .f64(location[2])
                    .bytes(data)
                    .i64(*seq)
                    .f32(*distance)
                    .u8(flags(false, category));
                if let Some(c) = category {
                    w.utf(c);
                }
            }
            Self::Authenticate { player, secret } => {
                w.uuid(*player);
                w.0.extend_from_slice(secret);
            }
            Self::Ping { id, timestamp } => {
                w.uuid(*id).i64(*timestamp);
            }
            Self::AuthenticateAck { nonce } => {
                if let Some(n) = nonce {
                    w.0.extend_from_slice(n);
                }
            }
            Self::ConnectionCheck { check } => {
                if let Some((player, nonce)) = check {
                    w.uuid(*player);
                    w.0.extend_from_slice(nonce);
                }
            }
            Self::KeepAlive | Self::ConnectionCheckAck => {}
        }
        w.0
    }

    pub fn decode(b: &[u8]) -> Res<Self> {
        let mut r = Reader::new(b);
        let category = |r: &mut Reader, f: u8| -> Res<Option<String>> {
            if f & HAS_CATEGORY != 0 {
                Ok(Some(r.utf(16)?))
            } else {
                Ok(None)
            }
        };
        Ok(match r.u8()? {
            1 => Self::Mic {
                data: r.bytes(MAX_OPUS_PAYLOAD)?,
                seq: r.i64()?,
                whisper: r.bool()?,
            },
            2 => {
                let channel = r.uuid()?;
                let sender = r.uuid()?;
                let data = r.bytes(MAX_OPUS_PAYLOAD)?;
                let seq = r.i64()?;
                let distance = r.f32()?;
                let f = r.u8()?;
                Self::PlayerSound {
                    channel,
                    sender,
                    data,
                    seq,
                    distance,
                    whisper: f & WHISPER != 0,
                    category: category(&mut r, f)?,
                }
            }
            3 => {
                let channel = r.uuid()?;
                let sender = r.uuid()?;
                let data = r.bytes(MAX_OPUS_PAYLOAD)?;
                let seq = r.i64()?;
                let f = r.u8()?;
                Self::GroupSound {
                    channel,
                    sender,
                    data,
                    seq,
                    category: category(&mut r, f)?,
                }
            }
            4 => {
                let channel = r.uuid()?;
                let sender = r.uuid()?;
                let location = [r.f64()?, r.f64()?, r.f64()?];
                let data = r.bytes(MAX_OPUS_PAYLOAD)?;
                let seq = r.i64()?;
                let distance = r.f32()?;
                let f = r.u8()?;
                Self::LocationSound {
                    channel,
                    sender,
                    location,
                    data,
                    seq,
                    distance,
                    category: category(&mut r, f)?,
                }
            }
            5 => Self::Authenticate {
                player: r.uuid()?,
                secret: r.take(SECRET_LEN)?.try_into().expect("length checked"),
            },
            6 => Self::AuthenticateAck {
                nonce: if r.remaining() >= NONCE_LEN {
                    Some(r.take(NONCE_LEN)?.try_into().expect("length checked"))
                } else {
                    None
                },
            },
            7 => Self::Ping {
                id: r.uuid()?,
                timestamp: r.i64()?,
            },
            8 => Self::KeepAlive,
            9 => Self::ConnectionCheck {
                check: if r.remaining() >= 16 + NONCE_LEN {
                    Some((
                        r.uuid()?,
                        r.take(NONCE_LEN)?.try_into().expect("length checked"),
                    ))
                } else {
                    None
                },
            },
            10 => Self::ConnectionCheckAck,
            _ => return Err(DecodeError::Invalid("packet type")),
        })
    }
}

/// A datagram from the client: `0xFF`, the player's UUID, then the encrypted
/// packet as a length-prefixed array.
pub fn seal_to_server(player: Uuid, secret: &[u8; SECRET_LEN], packet: &Packet) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(MAGIC)
        .uuid(player)
        .bytes(&crypto::encrypt(secret, &packet.encode()));
    w.0
}

/// A datagram from the server: `0xFF`, then the encrypted packet as a
/// length-prefixed array.
pub fn seal_to_client(secret: &[u8; SECRET_LEN], packet: &Packet) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(MAGIC)
        .bytes(&crypto::encrypt(secret, &packet.encode()));
    w.0
}

/// The player a client datagram claims to be from, and its still-encrypted
/// body.
pub fn open_header_from_client(datagram: &[u8]) -> Res<(Uuid, Vec<u8>)> {
    let mut r = Reader::new(datagram);
    if r.u8()? != MAGIC {
        return Err(DecodeError::Invalid("magic"));
    }
    let player = r.uuid()?;
    Ok((player, r.bytes(4096)?))
}

/// The encrypted body of a server datagram.
pub fn open_header_from_server(datagram: &[u8]) -> Res<Vec<u8>> {
    let mut r = Reader::new(datagram);
    if r.u8()? != MAGIC {
        return Err(DecodeError::Invalid("magic"));
    }
    r.bytes(4096)
}

pub fn open_packet(secret: &[u8; SECRET_LEN], body: &[u8]) -> Option<Packet> {
    Packet::decode(&crypto::decrypt(secret, body)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    #[test]
    fn mic_packet_layout() {
        let p = Packet::Mic {
            data: vec![9, 8, 7],
            seq: 0x0102,
            whisper: true,
        };
        // type 1, varint length 3, bytes, i64 sequence, whisper flag.
        assert_eq!(
            p.encode(),
            [1, 3, 9, 8, 7, 0, 0, 0, 0, 0, 0, 1, 2, 1].to_vec()
        );
        assert_eq!(Packet::decode(&p.encode()), Ok(p));
    }

    #[test]
    fn player_sound_layout_and_round_trip() {
        let p = Packet::PlayerSound {
            channel: u(1),
            sender: u(2),
            data: vec![5],
            seq: 3,
            distance: 48.0,
            whisper: true,
            category: Some("c".into()),
        };
        let b = p.encode();
        assert_eq!(b[0], 2);
        assert_eq!(&b[1..17], u(1).as_bytes());
        assert_eq!(&b[17..33], u(2).as_bytes());
        assert_eq!(&b[33..35], &[1, 5]);
        assert_eq!(&b[35..43], &3i64.to_be_bytes());
        assert_eq!(&b[43..47], &48.0f32.to_be_bytes());
        assert_eq!(b[47], 0b11);
        assert_eq!(&b[48..], &[1, b'c']);
        assert_eq!(Packet::decode(&b), Ok(p));
    }

    #[test]
    fn every_packet_round_trips() {
        let all = [
            Packet::GroupSound {
                channel: u(3),
                sender: u(4),
                data: vec![1; 300],
                seq: -1,
                category: None,
            },
            Packet::LocationSound {
                channel: u(3),
                sender: u(4),
                location: [1.5, -2.0, 3.25],
                data: vec![],
                seq: 9,
                distance: 12.0,
                category: Some("x".into()),
            },
            Packet::Authenticate {
                player: u(5),
                secret: [3; 16],
            },
            Packet::AuthenticateAck { nonce: None },
            Packet::AuthenticateAck {
                nonce: Some([7; NONCE_LEN]),
            },
            Packet::Ping {
                id: u(6),
                timestamp: 123_456_789,
            },
            Packet::KeepAlive,
            Packet::ConnectionCheck { check: None },
            Packet::ConnectionCheck {
                check: Some((u(8), [5; NONCE_LEN])),
            },
            Packet::ConnectionCheckAck,
        ];
        for p in all {
            assert_eq!(Packet::decode(&p.encode()), Ok(p.clone()), "{p:?}");
        }
        assert!(Packet::decode(&[0x7f]).is_err());
        assert_eq!(Packet::decode(&[1, 5, 1]), Err(DecodeError::Truncated));
    }

    #[test]
    fn datagram_framing_and_encryption() {
        let secret = [0x42; 16];
        let player = u(77);
        let packet = Packet::KeepAlive;
        let up = seal_to_server(player, &secret, &packet);
        assert_eq!(up[0], 0xFF);
        assert_eq!(&up[1..17], player.as_bytes());
        let (who, body) = open_header_from_client(&up).unwrap();
        assert_eq!(who, player);
        assert_eq!(open_packet(&secret, &body), Some(packet.clone()));
        assert!(open_packet(&[0; 16], &body).is_none());

        let down = seal_to_client(&secret, &packet);
        assert_eq!(down[0], 0xFF);
        let body = open_header_from_server(&down).unwrap();
        assert_eq!(open_packet(&secret, &body), Some(packet));
        assert!(open_header_from_server(&[0x00, 0]).is_err());
    }

    #[test]
    fn secret_message_round_trip() {
        let m = SecretMsg {
            secret: [9; 16],
            connection_id: None,
            server_port: 24454,
            player: u(10),
            codec: Codec::Audio,
            mtu: 1024,
            distance: 48.0,
            keep_alive_ms: 1000,
            groups_enabled: true,
            voice_host: "voice.example:24454".into(),
            allow_recording: false,
        };
        let b = m.encode();
        assert_eq!(&b[..16], &[9; 16]);
        assert_eq!(&b[16..20], &24454i32.to_be_bytes());
        assert_eq!(SecretMsg::decode(&b), Ok(m.clone()));
        assert_eq!(decode_request_secret(&encode_request_secret(20)), Ok(20));
        let v21 = SecretMsg {
            connection_id: Some(u(11)),
            ..m
        };
        let b = v21.encode();
        assert_eq!(&b[16..32], u(11).as_bytes());
        assert_eq!(SecretMsg::decode_for(&b, 21), Ok(v21));
    }

    #[test]
    fn groups_round_trip() {
        let g = Group {
            id: u(1),
            name: "Base".into(),
            has_password: true,
            persistent: false,
            hidden: false,
            kind: 2,
        };
        assert_eq!(Group::decode(&g.encode()), Ok(g));
        let mut w = Writer::new();
        w.bool(true).uuid(u(9)).bool(false);
        assert_eq!(decode_joined_group(&w.0), Ok((Some(u(9)), false)));
        assert_eq!(decode_joined_group(&[0, 1]), Ok((None, true)));
        assert_eq!(encode_client_state(true, false), vec![1, 0]);
    }

    #[test]
    fn player_state_flags() {
        let mut s = PlayerState::new(u(1), "Alex");
        s.disabled = true;
        s.disconnected = true;
        s.group = Some(u(2));
        let b = s.encode();
        assert_eq!(b[0], 0b11_0100);
        assert_eq!(PlayerState::decode(&b), Ok(s.clone()));
        let many = decode_states(&encode_states(&[s.clone(), PlayerState::new(u(3), "B")]));
        assert_eq!(many.unwrap().len(), 2);
        assert_eq!(decode_update_state(&encode_update_state(true)), Ok(true));
        assert_eq!(decode_remove_state(&encode_remove_state(u(4))), Ok(u(4)));
    }
}
