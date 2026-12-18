//! Plasmo Voice's game-connection packets, on the plugin channel
//! `plasmo:voice/v2`: one id byte, then the body (no length prefix).

use uuid::Uuid;

use super::wire::{In, Out, Res};

pub const CHANNEL: &str = "plasmo:voice/v2";
/// Announced alongside [`CHANNEL`], as Plasmo's own client does.
pub const INSTALLED_CHANNEL: &str = "plasmo:voice/v2/installed";

/// What this client says it is: Plasmo rejects a different major version
/// or one older than the server's minimum (2.0.0 by default).
pub const MOD_VERSION: &str = "2.1.7";

/// Java's `UUID.nameUUIDFromBytes`: an MD5-based (version 3) UUID of the
/// bytes alone. Plasmo derives activation and source-line ids this way.
pub fn name_uuid(name: &str) -> Uuid {
    let mut b = md5::compute(name.as_bytes()).0;
    b[6] = (b[6] & 0x0F) | 0x30;
    b[8] = (b[8] & 0x3F) | 0x80;
    Uuid::from_bytes(b)
}

pub fn activation_id(name: &str) -> Uuid {
    name_uuid(&format!("{name}_activation"))
}

#[derive(Clone, Debug, PartialEq)]
pub struct CodecInfo {
    pub name: String,
    pub params: Vec<(String, String)>,
}

impl CodecInfo {
    fn read(r: &mut In) -> Res<Self> {
        Ok(Self {
            name: r.utf()?,
            params: r.list(|r| Ok((r.utf()?, r.utf()?)))?,
        })
    }

    pub fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Activation {
    pub id: Uuid,
    pub name: String,
    pub distances: Vec<i32>,
    pub default_distance: i32,
    pub proximity: bool,
    pub stereo: bool,
    pub encoder: Option<CodecInfo>,
}

impl Activation {
    fn read(r: &mut In) -> Res<Self> {
        let name = r.utf()?;
        let _translation = r.utf()?;
        let _icon = r.utf()?;
        let distances = r.list(In::i32)?;
        let default_distance = r.i32()?;
        let proximity = r.bool()?;
        let _transitive = r.bool()?;
        let stereo = r.bool()?;
        let encoder = r.opt(CodecInfo::read)?;
        let _weight = r.i32()?;
        Ok(Self {
            id: activation_id(&name),
            name,
            distances,
            default_distance,
            proximity,
            stereo,
            encoder,
        })
    }
}

fn read_pos(r: &mut In) -> Res<[f64; 3]> {
    Ok([r.f64()?, r.f64()?, r.f64()?])
}

/// A `McGameProfile`: id, name, then signed properties (skipped).
fn read_profile(r: &mut In) -> Res<(Uuid, String)> {
    let id = r.uuid()?;
    let name = r.utf()?;
    r.list(|r| {
        r.utf()?;
        r.utf()?;
        r.utf()
    })?;
    Ok((id, name))
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerInfo {
    pub id: Uuid,
    pub nick: String,
    pub muted: bool,
    pub voice_disabled: bool,
    pub mic_muted: bool,
}

impl PlayerInfo {
    fn read(r: &mut In) -> Res<Self> {
        Ok(Self {
            id: r.uuid()?,
            nick: r.utf()?,
            muted: r.bool()?,
            voice_disabled: r.bool()?,
            mic_muted: r.bool()?,
        })
    }
}

/// Where a source's sound comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum SourceKind {
    Player(PlayerInfo),
    Entity(i32),
    Static([f64; 3]),
    /// Played at the listener (or offset from them).
    Direct {
        relative: Option<[f64; 3]>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SourceInfo {
    pub id: Uuid,
    pub state: u8,
    pub decoder: Option<CodecInfo>,
    pub stereo: bool,
    pub line: Uuid,
    pub kind: SourceKind,
}

impl SourceInfo {
    fn read(r: &mut In) -> Res<Self> {
        let kind_name = r.utf()?;
        let _addon = r.utf()?;
        let id = r.uuid()?;
        let _name = r.opt(In::utf)?;
        let state = r.u8()?;
        let decoder = r.opt(CodecInfo::read)?;
        let stereo = r.bool()?;
        let line = r.uuid()?;
        let _icon_visible = r.bool()?;
        let _angle = r.i32()?;
        let kind = match kind_name.as_str() {
            "PLAYER" => SourceKind::Player(PlayerInfo::read(r)?),
            "ENTITY" => SourceKind::Entity(r.i32()?),
            "STATIC" => {
                let pos = read_pos(r)?;
                let _look = read_pos(r)?;
                SourceKind::Static(pos)
            }
            _ => {
                let _sender = r.opt(read_profile)?;
                let relative = r.opt(read_pos)?;
                let _camera_relative = r.bool()?;
                SourceKind::Direct { relative }
            }
        };
        Ok(Self {
            id,
            state,
            decoder,
            stereo,
            line,
            kind,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub server_id: Uuid,
    pub sample_rate: i32,
    pub mtu: i32,
    pub encoder: Option<CodecInfo>,
    /// The audio key, wrapped with the client's RSA key.
    pub wrapped_key: Option<Vec<u8>>,
    pub activations: Vec<Activation>,
}

/// A packet from the server; ones the client has no use for are `Other`.
#[derive(Clone, Debug, PartialEq)]
pub enum FromServer {
    Connection { secret: Uuid, ip: String, port: i32 },
    PlayerInfoRequest,
    Config(Config),
    PlayerList(Vec<PlayerInfo>),
    PlayerInfoUpdate(PlayerInfo),
    PlayerDisconnect(Uuid),
    SourceInfo(SourceInfo),
    SourceAudioEnd { source: Uuid, seq: i64 },
    ActivationRegister(Activation),
    ActivationUnregister(Uuid),
    Other(u8),
}

impl FromServer {
    pub fn decode(b: &[u8]) -> Res<Self> {
        let mut r = In::new(b);
        Ok(match r.u8()? {
            1 => Self::Connection {
                secret: r.uuid()?,
                ip: r.utf()?,
                port: r.i32()?,
            },
            2 => Self::PlayerInfoRequest,
            3 => {
                let server_id = r.uuid()?;
                let sample_rate = r.i32()?;
                let mtu = r.i32()?;
                let encoder = r.opt(CodecInfo::read)?;
                let wrapped_key = r.opt(|r| {
                    let _algorithm = r.utf()?;
                    r.bytes()
                })?;
                r.list(|r| {
                    r.utf()?;
                    r.utf()?;
                    r.utf()?;
                    r.f64()?;
                    r.i32()?;
                    r.opt(|r| r.list(read_profile))?;
                    Ok(())
                })?;
                let activations = r.list(Activation::read)?;
                // Permissions and the icon settings follow; nothing here
                // reads them.
                Self::Config(Config {
                    server_id,
                    sample_rate,
                    mtu,
                    encoder,
                    wrapped_key,
                    activations,
                })
            }
            7 => Self::PlayerList(r.list(PlayerInfo::read)?),
            8 => Self::PlayerInfoUpdate(PlayerInfo::read(&mut r)?),
            9 => Self::PlayerDisconnect(r.uuid()?),
            16 => Self::SourceInfo(SourceInfo::read(&mut r)?),
            18 => Self::SourceAudioEnd {
                source: r.uuid()?,
                seq: r.i64()?,
            },
            19 => Self::ActivationRegister(Activation::read(&mut r)?),
            20 => Self::ActivationUnregister(r.uuid()?),
            other => Self::Other(other),
        })
    }
}

/// The client's answer to the server's player info request.
pub fn player_info(
    voice_disabled: bool,
    mic_muted: bool,
    minecraft_version: &str,
    public_key_der: &[u8],
) -> Vec<u8> {
    let mut o = Out::new();
    o.u8(10)
        .bool(voice_disabled)
        .bool(mic_muted)
        .utf(minecraft_version)
        .utf(MOD_VERSION)
        .bytes(public_key_der);
    o.0
}

pub fn language_request(language: &str) -> Vec<u8> {
    let mut o = Out::new();
    o.u8(5).utf(language);
    o.0
}

pub fn player_state(voice_disabled: bool, mic_muted: bool) -> Vec<u8> {
    let mut o = Out::new();
    o.u8(11).bool(voice_disabled).bool(mic_muted);
    o.0
}

pub fn player_audio_end(seq: i64, activation: Uuid, distance: i16) -> Vec<u8> {
    let mut o = Out::new();
    o.u8(12).i64(seq).uuid(activation).i16(distance);
    o.0
}

pub fn source_info_request(source: Uuid) -> Vec<u8> {
    let mut o = Out::new();
    o.u8(15).uuid(source);
    o.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_match_java_name_uuid_from_bytes() {
        // UUID.nameUUIDFromBytes("".getBytes()) in Java.
        assert_eq!(
            name_uuid("").to_string(),
            "d41d8cd9-8f00-3204-a980-0998ecf8427e"
        );
        assert_eq!(name_uuid("x").get_version_num(), 3);
    }

    fn codec(o: &mut Out) {
        o.utf("opus").i32(1).utf("mode").utf("VOIP");
    }

    #[test]
    fn config_reads_activations_past_source_lines() {
        let mut o = Out::new();
        o.u8(3)
            .uuid(Uuid::from_u128(1))
            .i32(48_000)
            .i32(1024)
            .bool(true);
        codec(&mut o);
        o.bool(true).utf("AES/CBC/PKCS5Padding").bytes(&[1, 2, 3]);
        // One source line with one player profile with one property.
        o.i32(1)
            .utf("proximity")
            .utf("t")
            .utf("i")
            .f64(1.0)
            .i32(1)
            .bool(true)
            .i32(1)
            .uuid(Uuid::from_u128(2))
            .utf("Alex")
            .i32(1)
            .utf("textures")
            .utf("v")
            .utf("");
        // One activation.
        o.i32(1)
            .utf("proximity")
            .utf("t")
            .utf("i")
            .i32(3)
            .i32(8)
            .i32(16)
            .i32(32)
            .i32(16)
            .bool(true)
            .bool(false)
            .bool(false)
            .bool(false)
            .i32(1);
        // Permissions.
        o.i32(1).utf("pv.activation.proximity").bool(true);
        let FromServer::Config(c) = FromServer::decode(&o.0).unwrap() else {
            panic!()
        };
        assert_eq!(c.sample_rate, 48_000);
        assert_eq!(c.wrapped_key, Some(vec![1, 2, 3]));
        assert_eq!(
            c.encoder.as_ref().and_then(|e| e.param("mode")),
            Some("VOIP")
        );
        assert_eq!(c.activations.len(), 1);
        let a = &c.activations[0];
        assert_eq!((a.default_distance, a.proximity), (16, true));
        assert_eq!(a.distances, vec![8, 16, 32]);
        assert_eq!(a.id, activation_id("proximity"));
    }

    #[test]
    fn player_source_info() {
        let mut o = Out::new();
        o.u8(16)
            .utf("PLAYER")
            .utf("pv-addon")
            .uuid(Uuid::from_u128(5))
            .bool(false)
            .u8(1)
            .bool(false)
            .bool(false)
            .uuid(Uuid::from_u128(6))
            .bool(true)
            .i32(360)
            .uuid(Uuid::from_u128(7))
            .utf("Steve")
            .bool(false)
            .bool(false)
            .bool(false);
        let FromServer::SourceInfo(s) = FromServer::decode(&o.0).unwrap() else {
            panic!()
        };
        assert_eq!(s.id, Uuid::from_u128(5));
        match s.kind {
            SourceKind::Player(p) => {
                assert_eq!((p.id, p.nick.as_str()), (Uuid::from_u128(7), "Steve"))
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn player_info_layout() {
        let b = player_info(false, true, "26.4", &[9, 9]);
        assert_eq!(&b[..3], &[10, 0, 1]);
        assert_eq!(&b[3..5], &[0, 4]);
        assert_eq!(&b[5..9], b"26.4");
        assert_eq!(&b[b.len() - 6..], &[0, 0, 0, 2, 9, 9]);
    }
}
