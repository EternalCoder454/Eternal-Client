//! Eternal: cookies and server transfers (vanilla 1.20.5+
//! `ClientCommonPacketListenerImpl.handleStoreCookie`, `handleRequestCookie`
//! and `handleTransfer`).
//!
//! A server stores key -> bytes on the client with `store_cookie`, asks for
//! them back with `cookie_request` (login, configuration and game phases),
//! and `transfer`s the client to another host, which then reads them. Only a
//! transfer carries the map over; a normal connect starts empty.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::wire::{write_utf, write_varint};
use pomme_protocol::{Direction, PacketTable, Phase};

/// `ClientboundStoreCookiePacket`'s `ByteBufCodecs.byteArray(5120)`.
pub const MAX_COOKIE_BYTES: usize = 5120;

/// The cookies a connection holds. A handle: clones share one map, so the
/// network phases and the code that hands them to a transfer see the same
/// cookies.
#[derive(Clone, Default, Debug)]
pub struct Cookies(Arc<Mutex<HashMap<String, Vec<u8>>>>);

impl Cookies {
    pub fn store(&self, key: String, payload: Vec<u8>) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key, payload);
    }

    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .cloned()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// An independent copy, which a transferred connection starts from.
    pub fn snapshot(&self) -> Self {
        Self(Arc::new(Mutex::new(
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        )))
    }
}

/// The cookie and transfer packets the game and configuration phases share.
#[derive(Debug, PartialEq)]
pub enum CookiePacket {
    Store {
        key: String,
        payload: Vec<u8>,
    },
    Request(String),
    Transfer {
        host: String,
        port: u16,
        /// 26.4: properties the next server's handshake carries.
        properties: Vec<(String, String)>,
    },
}

/// Decodes `name` if it is one of these packets, in either phase.
pub fn read(name: &str, r: &mut Reader) -> Option<DecodeResult<CookiePacket>> {
    Some(match name {
        "store_cookie" => (|| {
            Ok(CookiePacket::Store {
                key: r.identifier()?.to_owned(),
                payload: r.byte_array(MAX_COOKIE_BYTES)?.to_vec(),
            })
        })(),
        "cookie_request" => r
            .identifier()
            .map(|key| CookiePacket::Request(key.to_owned())),
        "transfer" => (|| {
            let host = r.utf(32767)?.to_owned();
            let port = r.varint()?;
            // 26.4's properties, for the next server's handshake; a 26.3
            // config-phase transfer ends before them.
            let mut properties = Vec::new();
            if r.remaining() > 0 {
                for _ in 0..r.varint()? {
                    let key = r.utf(32767)?.to_owned();
                    let value = r.utf(32767)?.to_owned();
                    if properties.len() < 64 {
                        properties.push((key, value));
                    }
                }
            }
            // Vanilla clamps nothing, but a port that can't exist can't be
            // connected to; it fails as a bad address.
            Ok(CookiePacket::Transfer {
                host,
                port: u16::try_from(port).map_err(|_| r.error("port over 65535"))?,
                properties,
            })
        })(),
        _ => return None,
    })
}

/// Reads a native game-phase frame; `None` if it isn't one of these packets.
pub fn read_game_frame(raw: &[u8]) -> Option<DecodeResult<CookiePacket>> {
    let mut r = Reader::new(raw);
    let id = r.varint().ok()?;
    let name = PacketTable::native().name_of(Phase::Game, Direction::Clientbound, id)?;
    let packet = read(name, &mut r)?;
    Some(packet.and_then(|packet| r.ensure_eof().map(|()| packet)))
}

/// `ServerboundCookieResponsePacket` as a native `phase` frame.
pub fn response_frame(phase: Phase, key: &str, payload: Option<&[u8]>) -> Option<Vec<u8>> {
    let id = PacketTable::native().id(phase, Direction::Serverbound, "cookie_response")?;
    let mut buf = Vec::new();
    write_varint(&mut buf, id);
    write_utf(&mut buf, key);
    buf.push(u8::from(payload.is_some()));
    if let Some(payload) = payload {
        write_varint(&mut buf, payload.len() as u32);
        buf.extend_from_slice(payload);
    }
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(phase: Phase, name: &str, body: &[u8]) -> Vec<u8> {
        let id = PacketTable::native()
            .id(phase, Direction::Clientbound, name)
            .unwrap_or_else(|| panic!("{name} missing"));
        let mut buf = Vec::new();
        write_varint(&mut buf, id);
        buf.extend_from_slice(body);
        buf
    }

    fn utf(s: &str) -> Vec<u8> {
        let mut b = Vec::new();
        write_utf(&mut b, s);
        b
    }

    #[test]
    fn transfer_reads_host_and_port() {
        let mut body = utf("play.example.com");
        write_varint(&mut body, 25570);
        let raw = frame(Phase::Game, "transfer", &body);
        assert_eq!(
            read_game_frame(&raw).unwrap().unwrap(),
            CookiePacket::Transfer {
                host: "play.example.com".into(),
                port: 25570,
                properties: Vec::new(),
            }
        );
        let raw = frame(Phase::Configuration, "transfer", &body);
        let mut r = Reader::new(&raw);
        let _ = r.varint();
        assert!(matches!(
            read("transfer", &mut r).unwrap().unwrap(),
            CookiePacket::Transfer { port: 25570, .. }
        ));
    }

    #[test]
    fn transfer_rejects_an_impossible_port() {
        let mut body = utf("h");
        write_varint(&mut body, 70000);
        assert!(
            read_game_frame(&frame(Phase::Game, "transfer", &body))
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn store_cookie_reads_key_and_bytes() {
        let mut body = utf("minecraft:session");
        write_varint(&mut body, 3);
        body.extend_from_slice(&[1, 2, 3]);
        assert_eq!(
            read_game_frame(&frame(Phase::Game, "store_cookie", &body))
                .unwrap()
                .unwrap(),
            CookiePacket::Store {
                key: "minecraft:session".into(),
                payload: vec![1, 2, 3]
            }
        );
    }

    #[test]
    fn store_cookie_over_5_kib_is_malformed() {
        let mut body = utf("a:b");
        write_varint(&mut body, MAX_COOKIE_BYTES as u32 + 1);
        body.extend(std::iter::repeat_n(0u8, MAX_COOKIE_BYTES + 1));
        assert!(
            read_game_frame(&frame(Phase::Game, "store_cookie", &body))
                .unwrap()
                .is_err()
        );
        let mut body = utf("a:b");
        write_varint(&mut body, MAX_COOKIE_BYTES as u32);
        body.extend(std::iter::repeat_n(0u8, MAX_COOKIE_BYTES));
        assert!(
            read_game_frame(&frame(Phase::Game, "store_cookie", &body))
                .unwrap()
                .is_ok()
        );
    }

    #[test]
    fn cookie_request_reads_the_key() {
        let raw = frame(Phase::Game, "cookie_request", &utf("a:b"));
        assert_eq!(
            read_game_frame(&raw).unwrap().unwrap(),
            CookiePacket::Request("a:b".into())
        );
    }

    #[test]
    fn other_packets_are_not_ours() {
        let raw = frame(Phase::Game, "keep_alive", &[0; 8]);
        assert!(read_game_frame(&raw).is_none());
    }

    #[test]
    fn response_frames_carry_an_optional_payload() {
        for phase in [Phase::Login, Phase::Configuration, Phase::Game] {
            let absent = response_frame(phase, "a:b", None).unwrap();
            let present = response_frame(phase, "a:b", Some(&[9, 8])).unwrap();
            assert_eq!(present.len(), absent.len() + 3);
            assert_eq!(&present[present.len() - 3..], &[2, 9, 8]);
            assert_eq!(absent[absent.len() - 1], 0);
        }
    }

    #[test]
    fn a_snapshot_is_independent_and_clones_share() {
        let jar = Cookies::default();
        jar.store("a:b".into(), vec![1]);
        let shared = jar.clone();
        shared.store("c:d".into(), vec![2]);
        assert_eq!(jar.get("c:d"), Some(vec![2]));
        let copy = jar.snapshot();
        jar.store("e:f".into(), vec![3]);
        assert_eq!(copy.len(), 2);
        assert_eq!(copy.get("a:b"), Some(vec![1]));
        assert_eq!(copy.get("e:f"), None);
    }
}
