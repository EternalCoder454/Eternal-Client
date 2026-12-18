//! A voice server core: hands out secrets, authenticates sessions over UDP and
//! relays each Mic packet to the players who are in range. The host supplies
//! who is where through [`Locator`]; the integrated server and the tests each
//! bring their own.

use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rand::Rng;
use uuid::Uuid;

use crate::crypto::SECRET_LEN;
use crate::opus::Codec;
use crate::proto::{self, Packet, SecretMsg};

pub trait Locator: Send + Sync {
    /// Distance in blocks between two players, or `None` when either is gone
    /// or they are in different dimensions.
    fn distance(&self, from: Uuid, to: Uuid) -> Option<f64>;
}

#[derive(Clone, Debug)]
pub struct Config {
    pub distance: f64,
    pub whisper_factor: f64,
    pub keep_alive_ms: i32,
    pub codec: Codec,
    /// Sent to clients as `voice_host`; empty means "where you connected".
    pub voice_host: String,
    /// Eternal: the SVC compatibility version spoken. From 21 the secret
    /// carries a connection id, the ack a nonce, and a session only talks
    /// once its connection check has echoed that nonce.
    pub version: i32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            distance: 48.0,
            whisper_factor: 0.5,
            keep_alive_ms: 1000,
            codec: Codec::Voip,
            voice_host: String::new(),
            version: proto::COMPATIBILITY_VERSION,
        }
    }
}

struct Peer {
    secret: [u8; SECRET_LEN],
    addr: Option<SocketAddr>,
    disabled: bool,
    /// Version 21: the ack's nonce, and whether the check echoed it.
    nonce: [u8; proto::NONCE_LEN],
    checked: bool,
}

pub struct VoiceServer {
    cfg: Config,
    socket: UdpSocket,
    port: u16,
    peers: Mutex<HashMap<Uuid, Peer>>,
    locator: Arc<dyn Locator>,
    stop: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl VoiceServer {
    /// Binds `bind` (port 0 picks a free one) and starts relaying.
    pub fn start(
        cfg: Config,
        locator: Arc<dyn Locator>,
        bind: SocketAddr,
    ) -> io::Result<Arc<Self>> {
        let socket = UdpSocket::bind(bind)?;
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        let port = socket.local_addr()?.port();
        let server = Arc::new(Self {
            cfg,
            socket,
            port,
            peers: Mutex::new(HashMap::new()),
            locator,
            stop: AtomicBool::new(false),
            thread: Mutex::new(None),
        });
        let worker = Arc::clone(&server);
        let handle = std::thread::Builder::new()
            .name("Eternal voice server".into())
            .spawn(move || worker.run())?;
        *server.thread.lock().expect("voice thread") = Some(handle);
        Ok(server)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Issues (or reissues) a player's secret, as the answer to their
    /// `voicechat:request_secret`.
    pub fn register(&self, player: Uuid) -> SecretMsg {
        let mut secret = [0u8; SECRET_LEN];
        rand::rng().fill_bytes(&mut secret);
        let mut nonce = [0u8; proto::NONCE_LEN];
        rand::rng().fill_bytes(&mut nonce);
        let v21 = self.cfg.version >= 21;
        self.peers.lock().expect("voice peers").insert(
            player,
            Peer {
                secret,
                addr: None,
                disabled: false,
                nonce,
                checked: !v21,
            },
        );
        SecretMsg {
            secret,
            connection_id: v21.then(|| {
                let mut id = [0u8; 16];
                rand::rng().fill_bytes(&mut id);
                Uuid::from_bytes(id)
            }),
            server_port: i32::from(self.port),
            player,
            codec: self.cfg.codec,
            mtu: 1024,
            distance: self.cfg.distance,
            keep_alive_ms: self.cfg.keep_alive_ms,
            groups_enabled: false,
            voice_host: self.cfg.voice_host.clone(),
            allow_recording: false,
        }
    }

    pub fn unregister(&self, player: Uuid) {
        self.peers.lock().expect("voice peers").remove(&player);
    }

    pub fn set_disabled(&self, player: Uuid, disabled: bool) {
        if let Some(p) = self.peers.lock().expect("voice peers").get_mut(&player) {
            p.disabled = disabled;
        }
    }

    pub fn is_connected(&self, player: Uuid) -> bool {
        self.peers
            .lock()
            .expect("voice peers")
            .get(&player)
            .is_some_and(|p| p.addr.is_some())
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.lock().expect("voice thread").take() {
            let _ = t.join();
        }
    }

    fn run(&self) {
        let mut buf = vec![0u8; 4096];
        let keep_alive = Duration::from_millis(self.cfg.keep_alive_ms.clamp(200, 10_000) as u64);
        let mut last_keep_alive = Instant::now();
        while !self.stop.load(Ordering::Relaxed) {
            if last_keep_alive.elapsed() >= keep_alive {
                last_keep_alive = Instant::now();
                let peers = self.peers.lock().expect("voice peers");
                for peer in peers.values() {
                    if let Some(addr) = peer.addr {
                        let _ = self.socket.send_to(
                            &proto::seal_to_client(&peer.secret, &Packet::KeepAlive),
                            addr,
                        );
                    }
                }
            }
            let (n, from) = match self.socket.recv_from(&mut buf) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let Ok((player, body)) = proto::open_header_from_client(&buf[..n]) else {
                continue;
            };
            let secret = match self.peers.lock().expect("voice peers").get(&player) {
                Some(p) => p.secret,
                None => continue,
            };
            let Some(packet) = proto::open_packet(&secret, &body) else {
                continue;
            };
            self.handle(player, secret, from, packet);
        }
    }

    fn reply(&self, secret: &[u8; SECRET_LEN], to: SocketAddr, packet: &Packet) {
        let _ = self
            .socket
            .send_to(&proto::seal_to_client(secret, packet), to);
    }

    fn handle(&self, player: Uuid, secret: [u8; SECRET_LEN], from: SocketAddr, packet: Packet) {
        match packet {
            Packet::Authenticate {
                player: claimed,
                secret: offered,
            } => {
                if claimed != player || offered != secret {
                    return;
                }
                let nonce = match self.peers.lock().expect("voice peers").get_mut(&player) {
                    Some(p) => {
                        p.addr = Some(from);
                        p.nonce
                    }
                    None => return,
                };
                let nonce = (self.cfg.version >= 21).then_some(nonce);
                self.reply(&secret, from, &Packet::AuthenticateAck { nonce });
            }
            Packet::KeepAlive => {
                if let Some(p) = self.peers.lock().expect("voice peers").get_mut(&player)
                    && p.addr.is_some()
                {
                    p.addr = Some(from);
                }
            }
            Packet::ConnectionCheck { check } => {
                if let Some(p) = self.peers.lock().expect("voice peers").get_mut(&player)
                    && (self.cfg.version < 21 || check == Some((player, p.nonce)))
                {
                    p.checked = true;
                } else {
                    return;
                }
                self.reply(&secret, from, &Packet::ConnectionCheckAck);
            }
            Packet::Ping { id, timestamp } => {
                self.reply(&secret, from, &Packet::Ping { id, timestamp });
            }
            Packet::Mic { data, seq, whisper } => self.relay(player, from, data, seq, whisper),
            _ => {}
        }
    }

    fn relay(&self, from_player: Uuid, from: SocketAddr, data: Vec<u8>, seq: i64, whisper: bool) {
        let range = if whisper {
            self.cfg.distance * self.cfg.whisper_factor
        } else {
            self.cfg.distance
        };
        let peers = self.peers.lock().expect("voice peers");
        // Only a session that authenticated from this address may talk.
        match peers.get(&from_player) {
            Some(p) if p.addr == Some(from) && !p.disabled && p.checked => {}
            _ => return,
        }
        for (&id, peer) in peers.iter() {
            if id == from_player || peer.disabled {
                continue;
            }
            let Some(addr) = peer.addr else { continue };
            let Some(distance) = self.locator.distance(from_player, id) else {
                continue;
            };
            if distance > range {
                continue;
            }
            self.reply(
                &peer.secret,
                addr,
                &Packet::PlayerSound {
                    channel: from_player,
                    sender: from_player,
                    data: data.clone(),
                    seq,
                    distance: range as f32,
                    whisper,
                    category: None,
                },
            );
        }
    }
}

impl Drop for VoiceServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FRAME_SAMPLES;
    use crate::client::{Event, Params, VoiceClient};
    use crate::gate::{Activation, Gate, Transmitter};
    use crate::receiver::SpeakerBank;
    use crate::source::{AudioSource, SineSource};

    struct Line(HashMap<(Uuid, Uuid), f64>);
    impl Locator for Line {
        fn distance(&self, a: Uuid, b: Uuid) -> Option<f64> {
            self.0.get(&(a, b)).or_else(|| self.0.get(&(b, a))).copied()
        }
    }

    fn connect(server: &VoiceServer, id: Uuid) -> VoiceClient {
        let m = server.register(id);
        let client = VoiceClient::connect(Params {
            addr: SocketAddr::from(([127, 0, 0, 1], server.port())),
            player: id,
            secret: m.secret,
            keep_alive_ms: 1000,
        })
        .unwrap();
        let ev = client
            .events
            .recv_timeout(Duration::from_secs(5))
            .expect("connected");
        assert_eq!(ev, Event::Connected);
        client
    }

    fn collect(client: &VoiceClient, want: usize) -> Vec<crate::client::Sound> {
        let mut out = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while out.len() < want && Instant::now() < deadline {
            if let Ok(Event::Sound(s)) = client.events.recv_timeout(Duration::from_millis(100)) {
                out.push(s);
            }
        }
        out
    }

    #[test]
    fn two_protocol_clients_talk_through_the_server() {
        let (alice, bob, far) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        let mut d = HashMap::new();
        d.insert((alice, bob), 10.0);
        d.insert((alice, far), 100.0);
        let server = VoiceServer::start(
            Config::default(),
            Arc::new(Line(d)),
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        let a = connect(&server, alice);
        let b = connect(&server, bob);
        let c = connect(&server, far);

        let mut tx = Transmitter::new(Codec::Voip, Gate::new(Activation::Voice, -50.0)).unwrap();
        let mut src = SineSource::new(440.0, 0.5);
        for _ in 0..5 {
            let mut f = vec![0; FRAME_SAMPLES];
            src.read(&mut f);
            a.send(tx.step(&f, false, false, false).unwrap());
        }
        let heard = collect(&b, 5);
        assert_eq!(heard.len(), 5);
        assert!(
            heard
                .iter()
                .all(|s| s.sender == alice && s.distance == Some(48.0))
        );
        assert_eq!(
            heard.iter().map(|s| s.seq).collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4]
        );
        // The listener decodes real audio.
        let mut bank = SpeakerBank::default();
        let pcm = bank
            .on_sound(alice, heard[0].seq, &heard[0].data)
            .unwrap()
            .pcm;
        assert_eq!(pcm.len(), FRAME_SAMPLES);
        // Out of range, and the sender hears nothing.
        assert!(collect(&c, 1).is_empty());
        assert!(collect(&a, 1).is_empty());

        // A deafened listener gets nothing, and whispers carry half as far.
        server.set_disabled(bob, true);
        let mut f = vec![0; FRAME_SAMPLES];
        src.read(&mut f);
        a.send(tx.step(&f, false, false, false).unwrap());
        assert!(collect(&b, 1).is_empty());
        server.set_disabled(bob, false);
        server.shutdown();
    }

    #[test]
    fn version_21_session_checks_its_nonce_then_talks() {
        let (alice, bob) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut d = HashMap::new();
        d.insert((alice, bob), 5.0);
        let server = VoiceServer::start(
            Config {
                version: 21,
                ..Config::default()
            },
            Arc::new(Line(d)),
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        let secret = server.register(alice);
        assert!(secret.connection_id.is_some());
        let b = connect(&server, bob);
        let a = VoiceClient::connect(Params {
            addr: SocketAddr::from(([127, 0, 0, 1], server.port())),
            player: alice,
            secret: secret.secret,
            keep_alive_ms: 1000,
        })
        .unwrap();
        assert_eq!(
            a.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::Connected)
        );
        // The check (sent at once, resent each second) unlocks the relay.
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut tx = Transmitter::new(Codec::Voip, Gate::new(Activation::Voice, -50.0)).unwrap();
        let mut src = SineSource::new(440.0, 0.5);
        let mut heard = Vec::new();
        while heard.is_empty() && Instant::now() < deadline {
            let mut f = vec![0; FRAME_SAMPLES];
            src.read(&mut f);
            a.send(tx.step(&f, false, false, false).unwrap());
            heard = collect_for(&b, Duration::from_millis(100));
        }
        assert!(!heard.is_empty(), "a checked version-21 session is relayed");
        server.shutdown();
    }

    fn collect_for(client: &VoiceClient, wait: Duration) -> Vec<crate::client::Sound> {
        let mut out = Vec::new();
        while let Ok(Event::Sound(s)) = client.events.recv_timeout(wait) {
            out.push(s);
        }
        out
    }

    #[test]
    fn bad_secret_never_connects() {
        let id = Uuid::from_u128(9);
        let server = VoiceServer::start(
            Config::default(),
            Arc::new(Line(HashMap::new())),
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        server.register(id);
        let mut client = VoiceClient::connect(Params {
            addr: SocketAddr::from(([127, 0, 0, 1], server.port())),
            player: id,
            secret: [1; 16],
            keep_alive_ms: 1000,
        })
        .unwrap();
        assert!(
            client
                .events
                .recv_timeout(Duration::from_millis(1500))
                .is_err()
        );
        assert!(!server.is_connected(id));
        client.stop();
        server.shutdown();
    }
}
