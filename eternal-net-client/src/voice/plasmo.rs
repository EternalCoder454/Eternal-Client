//! Eternal: voice chat on servers running Plasmo Voice 2.x. The server asks
//! for the player's info over `plasmo:voice/v2`; the client answers with an
//! RSA public key, gets the UDP address and secret, then the config with the
//! audio key wrapped by that RSA key. Microphone frames go out through the
//! proximity activation; sources the server announces are played where
//! they are (a player, an entity, a fixed point, or at the listener).

use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pomme_voice::client::Sound;
use pomme_voice::plasmo::crypto::{AudioKey, KeyPair};
use pomme_voice::plasmo::tcp::{self, Activation, FromServer, SourceInfo, SourceKind};
use pomme_voice::plasmo::udp;
use uuid::Uuid;

use super::{FrameCtx, Status, Voice};

#[derive(Default)]
pub(super) struct Plasmo {
    /// The server asked for the player's info; answered once the key is.
    asked: bool,
    answered: bool,
    /// Kept across server switches: making one takes a moment.
    pub(super) keys: Option<Arc<KeyPair>>,
    keys_pending: Option<crossbeam_channel::Receiver<Option<KeyPair>>>,
    /// The UDP secret of the running (or starting) session.
    secret: Option<Uuid>,
    /// Shared with the UDP session: Config fills it in.
    talk: Arc<Mutex<Option<udp::Talk>>>,
    activation: Option<Activation>,
    pub(super) codec: Option<pomme_voice::opus::Codec>,
    sources: HashMap<Uuid, SourceInfo>,
    /// Sources asked about and when, so a lost answer is asked again.
    requested: HashMap<Uuid, Instant>,
    sent_state: Option<(bool, bool)>,
}

impl Plasmo {
    pub(super) fn active(&self) -> bool {
        self.asked
    }

    /// A fresh state for a new server, keeping the key pair.
    pub(super) fn renewed(&self) -> Self {
        Self {
            keys: self.keys.clone(),
            ..Self::default()
        }
    }
}

/// The channels a Plasmo server sends on, for `minecraft:register`.
pub(super) const REGISTER: &[&str] = &[tcp::CHANNEL, tcp::INSTALLED_CHANNEL];

/// Sources remembered at once; a server announcing more is misbehaving.
const MAX_SOURCES: usize = 1024;
/// How long a source info request waits before it's asked again.
const REQUEST_AGAIN: Duration = Duration::from_secs(5);

fn send(ctx: &FrameCtx, data: Vec<u8>) {
    ctx.sender
        .send(pomme_protocol::serverbound::GamePacket::CustomPayload {
            id: tcp::CHANNEL.into(),
            data,
        });
}

impl Voice {
    pub(super) fn handle_plasmo(&mut self, ctx: &FrameCtx, data: &[u8]) {
        if !self.settings.enabled || self.secret.is_some() {
            // Off, or Simple Voice Chat is already the server's voice.
            return;
        }
        let packet = match FromServer::decode(data) {
            Ok(p) => p,
            Err(e) => {
                tracing::debug!("voice chat: unreadable Plasmo packet ({e})");
                return;
            }
        };
        match packet {
            FromServer::PlayerInfoRequest => {
                self.plasmo.asked = true;
                // The server asks again at 1, 3, 5, 10 and 15 s until a
                // UDP ping arrives; answering each would restart the
                // handshake, so only the first is answered.
                if self.plasmo.answered {
                    return;
                }
                if self.plasmo.keys.is_some() {
                    self.plasmo_answer(ctx);
                } else if self.plasmo.keys_pending.is_none() {
                    let (tx, rx) = crossbeam_channel::bounded(1);
                    self.plasmo.keys_pending = Some(rx);
                    let _ = std::thread::Builder::new()
                        .name("Eternal Plasmo key".into())
                        .spawn(move || {
                            let _ = tx.send(KeyPair::generate());
                        });
                }
            }
            FromServer::Connection { secret, ip, port } => {
                self.plasmo_connect(secret, ip, port);
            }
            FromServer::Config(config) => self.plasmo_config(config),
            FromServer::SourceInfo(info) => {
                self.plasmo.requested.remove(&info.id);
                if self.plasmo.sources.len() >= MAX_SOURCES
                    && !self.plasmo.sources.contains_key(&info.id)
                {
                    return;
                }
                self.plasmo.sources.insert(info.id, info);
            }
            FromServer::SourceAudioEnd { source, .. } => {
                if let Some(SourceKind::Player(p)) =
                    self.plasmo.sources.get(&source).map(|s| &s.kind)
                {
                    self.speaking.remove(&p.id);
                }
            }
            FromServer::ActivationRegister(a) => {
                if self.plasmo.activation.is_none() && a.proximity {
                    self.plasmo.activation = Some(a);
                }
            }
            FromServer::PlayerDisconnect(id) => {
                self.speaking.remove(&id);
                self.plasmo
                    .sources
                    .retain(|_, s| !matches!(&s.kind, SourceKind::Player(p) if p.id == id));
            }
            _ => {}
        }
    }

    fn plasmo_answer(&mut self, ctx: &FrameCtx) {
        let Some(keys) = &self.plasmo.keys else {
            return;
        };
        send(
            ctx,
            tcp::player_info(
                self.settings.deafened,
                self.settings.muted,
                "26.4",
                &keys.public_der,
            ),
        );
        self.plasmo.answered = true;
    }

    /// Connection: open UDP now. Plasmo registers the client by its first
    /// ping and only then sends Config, which [`Self::plasmo_config`] hands
    /// to the running session.
    fn plasmo_connect(&mut self, secret: Uuid, ip: String, port: i32) {
        if self.plasmo.secret == Some(secret) && (self.session.is_some() || self.pending.is_some())
        {
            return;
        }
        tracing::info!("voice chat: Plasmo Voice");
        self.plasmo.secret = Some(secret);
        self.plasmo.talk = Arc::new(Mutex::new(None));
        let talk = self.plasmo.talk.clone();
        self.session = None;
        let target = self.target.clone();
        let host = if ip.is_empty() || ip == "0.0.0.0" {
            None
        } else {
            Some(ip)
        };
        let port = u16::try_from(port).unwrap_or(0);
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.pending = Some(rx);
        self.status = Status::Connecting;
        let spawned = std::thread::Builder::new()
            .name("Eternal voice connect".into())
            .spawn(move || {
                let addr: Option<SocketAddr> = match &host {
                    Some(h) => (h.as_str(), port)
                        .to_socket_addrs()
                        .ok()
                        .and_then(|mut a| a.next()),
                    None => target.ip.map(|ip| SocketAddr::new(ip, port)).or_else(|| {
                        let (h, _) = super::split_host(&target.host);
                        (h.as_str(), port)
                            .to_socket_addrs()
                            .ok()
                            .and_then(|mut a| a.next())
                    }),
                };
                let result = match addr {
                    Some(addr) => udp::connect(udp::Params {
                        addr,
                        host: host.unwrap_or_else(|| super::split_host(&target.host).0),
                        secret,
                        talk,
                    })
                    .map_err(|e| e.to_string()),
                    None => Err("the voice server's address did not resolve".to_owned()),
                };
                let _ = tx.send(result);
            });
        if spawned.is_err() {
            self.status = Status::Failed("could not start the voice connection".into());
        }
    }

    fn plasmo_config(&mut self, config: tcp::Config) {
        if self.plasmo.secret.is_none() {
            return;
        }
        let key = match (&config.wrapped_key, &self.plasmo.keys) {
            (Some(wrapped), Some(keys)) => match keys.unwrap_key(wrapped) {
                Some(k) => Some(AudioKey(k)),
                None => {
                    self.status =
                        Status::Failed("Plasmo Voice: the audio key didn't decrypt".into());
                    return;
                }
            },
            // Encrypted, but this client sent no key: audio in the clear
            // would be unreadable to everyone.
            (Some(_), None) => {
                self.status = Status::Failed("Plasmo Voice: no key for the audio".into());
                return;
            }
            (None, _) => None,
        };
        let activation = config
            .activations
            .iter()
            .find(|a| a.name == "proximity")
            .or_else(|| config.activations.iter().find(|a| a.proximity))
            .cloned();
        let Some(activation) = activation.or_else(|| self.plasmo.activation.clone()) else {
            self.status = Status::Failed("Plasmo Voice: the server has no proximity chat".into());
            return;
        };
        let codec = match config
            .encoder
            .as_ref()
            .or(activation.encoder.as_ref())
            .and_then(|e| e.param("mode"))
        {
            Some("AUDIO") => pomme_voice::opus::Codec::Audio,
            Some("RESTRICTED_LOWDELAY") => pomme_voice::opus::Codec::RestrictedLowDelay,
            _ => pomme_voice::opus::Codec::Voip,
        };
        if self.plasmo.codec != Some(codec) {
            // The capture's encoder follows the codec; restart it.
            self.plasmo.codec = Some(codec);
            self.capture_kind = None;
        }
        let distance = activation.default_distance.clamp(1, i32::from(i16::MAX)) as i16;
        // Whispering uses the nearest distance the server lists below the
        // normal one: it may refuse distances it doesn't list.
        let whisper_distance = activation
            .distances
            .iter()
            .copied()
            .filter(|d| (1..i32::from(distance)).contains(d))
            .max()
            .map(|d| d as i16);
        self.plasmo_range = f32::from(distance);
        *self
            .plasmo
            .talk
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(udp::Talk {
            key,
            activation: activation.id,
            distance,
            whisper_distance,
        });
        self.plasmo.activation = Some(activation);
    }

    /// Once a frame: the key pair, once made, answers the waiting request;
    /// mute and deafen changes go to the server.
    pub(super) fn plasmo_frame(&mut self, ctx: &FrameCtx) {
        if self.secret.is_some() {
            // Simple Voice Chat won on this server.
            return;
        }
        if let Some(rx) = &self.plasmo.keys_pending
            && let Ok(keys) = rx.try_recv()
        {
            self.plasmo.keys_pending = None;
            match keys {
                Some(k) => {
                    self.plasmo.keys = Some(Arc::new(k));
                    if self.plasmo.asked && !self.plasmo.answered {
                        self.plasmo_answer(ctx);
                    }
                }
                None => self.status = Status::Failed("Plasmo Voice: no key".into()),
            }
        }
        if self.plasmo.activation.is_some() && self.status == Status::Connected {
            let state = (self.settings.deafened, self.settings.muted);
            if self.plasmo.sent_state != Some(state) {
                self.plasmo.sent_state = Some(state);
                send(ctx, tcp::player_state(state.0, state.1));
            }
        }
    }

    pub(super) fn plasmo_speech_ended(&mut self, ctx: &FrameCtx, seq: i64, distance: i16) {
        if let Some(a) = &self.plasmo.activation {
            send(ctx, tcp::player_audio_end(seq, a.id, distance));
        }
    }

    /// A Plasmo source frame as the shared playback path wants it: the
    /// speaking player's id, or the position it plays at. `None` while the
    /// source is unknown or its info is out of date (asked for again).
    pub(super) fn plasmo_place(&mut self, ctx: &FrameCtx, mut sound: Sound) -> Option<Sound> {
        let known = self.plasmo.sources.get(&sound.channel);
        // A different state byte means the source changed (moved, new
        // decoder): Plasmo's own client asks for its info again.
        let stale = known.is_some_and(|i| sound.state.is_some_and(|s| s != i.state));
        if known.is_none() || stale {
            let due = self
                .plasmo
                .requested
                .get(&sound.channel)
                .is_none_or(|t| t.elapsed() >= REQUEST_AGAIN);
            if due && self.plasmo.requested.len() < MAX_SOURCES {
                self.plasmo.requested.insert(sound.channel, Instant::now());
                send(ctx, tcp::source_info_request(sound.channel));
            }
            if known.is_none() {
                return None;
            }
        }
        let info = known?;
        match &info.kind {
            SourceKind::Player(p) => sound.sender = p.id,
            // Plasmo's `EntityAudioSource` follows any entity; the eyes of a
            // living one, the middle of anything else.
            SourceKind::Entity(id) => {
                if let Some(e) = ctx.entities.living.get(id) {
                    sound.location = Some([e.position.x, e.position.y + 1.0, e.position.z]);
                } else {
                    let e = ctx.non_living?.get(*id)?;
                    sound.location = Some([e.position.x, e.position.y + 0.5, e.position.z]);
                }
            }
            SourceKind::Static(pos) => sound.location = Some(*pos),
            SourceKind::Direct { relative } => {
                let r = relative.unwrap_or([0.0; 3]);
                sound.location = Some([
                    ctx.listener.x + r[0],
                    ctx.listener.y + r[1],
                    ctx.listener.z + r[2],
                ]);
            }
        }
        if sound.distance == Some(0.0) {
            sound.distance = Some(self.plasmo_range);
        }
        Some(sound)
    }
}

#[cfg(test)]
mod tests {
    use std::net::UdpSocket;

    use eternal_game::net::sender::{Outbound, PacketSender};
    use pomme_protocol::serverbound::GamePacket;
    use pomme_voice::plasmo::wire::{In, Out};
    use rsa::Pkcs1v15Encrypt;

    use super::*;

    fn sent(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Outbound>) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Ok(o) = rx.try_recv() {
            if let Outbound::Packet(p) = o
                && let GamePacket::CustomPayload { id, data } = *p
                && id == tcp::CHANNEL
            {
                out.push(data);
            }
        }
        out
    }

    /// The whole handshake against a fake Plasmo server: player info with
    /// an RSA key, connection and config with the wrapped audio key, the UDP
    /// registration ping, then a source frame placed at its player.
    #[test]
    fn handshake_with_a_fake_plasmo_server() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let sender = PacketSender::new(tx);
        let audio = eternal_audio::AudioEngine::silent();
        let entities = eternal_game::entity::EntityStore::new();
        let ctx = FrameCtx {
            audio: &audio,
            sender: &sender,
            entities: &entities,
            non_living: None,
            listener: glam::DVec3::ZERO,
            ptt_held: false,
            whisper: false,
            settings_open: false,
        };
        let mut v = Voice::default();
        v.settings.enabled = true;
        v.target.host = "127.0.0.1".into();

        v.handle_plasmo(&ctx, &[2]);
        let deadline = Instant::now() + Duration::from_secs(30);
        let info = loop {
            v.plasmo_frame(&ctx);
            if let Some(p) = sent(&mut rx).pop() {
                break p;
            }
            assert!(Instant::now() < deadline, "no player info");
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut r = In::new(&info);
        assert_eq!(r.u8().unwrap(), 10);
        r.bool().unwrap();
        r.bool().unwrap();
        r.utf().unwrap();
        assert_eq!(r.utf().unwrap(), tcp::MOD_VERSION);
        let public = {
            use rsa::pkcs8::DecodePublicKey;
            rsa::PublicKey::from_public_key_der(&r.bytes().unwrap()).unwrap()
        };

        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let secret = Uuid::from_u128(77);
        let mut o = Out::new();
        o.u8(1)
            .uuid(secret)
            .utf("0.0.0.0")
            .i32(i32::from(server.local_addr().unwrap().port()));
        v.target.ip = Some("127.0.0.1".parse().unwrap());
        v.handle_plasmo(&ctx, &o.0);

        let key = AudioKey([5; 16]);
        let wrapped = public
            .encrypt(&mut rand::rng(), Pkcs1v15Encrypt, &key.0)
            .unwrap();
        let mut o = Out::new();
        o.u8(3)
            .uuid(Uuid::from_u128(1))
            .i32(48_000)
            .i32(1024)
            .bool(false);
        o.bool(true).utf("AES/CBC/PKCS5Padding").bytes(&wrapped);
        o.i32(0);
        o.i32(1)
            .utf("proximity")
            .utf("")
            .utf("")
            .i32(1)
            .i32(16)
            .i32(16)
            .bool(true)
            .bool(false)
            .bool(false)
            .bool(false)
            .i32(1);
        o.i32(0);
        v.handle_plasmo(&ctx, &o.0);

        let client = loop {
            if let Some(rx) = &v.pending
                && let Ok(result) = rx.recv_timeout(Duration::from_secs(5))
            {
                break result.unwrap();
            }
        };
        let mut buf = [0u8; 2048];
        let (n, from) = server.recv_from(&mut buf).unwrap();
        let (got, ping) = udp::decode(&buf[..n]).unwrap();
        assert_eq!(got, secret);
        assert!(matches!(ping, udp::Datagram::Ping { .. }));

        // A player source, announced, then heard.
        let source = Uuid::from_u128(500);
        let speaker = Uuid::from_u128(600);
        let mut o = Out::new();
        o.u8(16)
            .utf("PLAYER")
            .utf("plasmovoice")
            .uuid(source)
            .bool(false)
            .u8(0)
            .bool(false)
            .bool(false)
            .uuid(Uuid::from_u128(2))
            .bool(true)
            .i32(360)
            .uuid(speaker)
            .utf("Alex")
            .bool(false)
            .bool(false)
            .bool(false);
        v.handle_plasmo(&ctx, &o.0);
        let frame = udp::Datagram::SourceAudio {
            seq: 1,
            data: key.encrypt(&[1, 2, 3]),
            source,
            state: 0,
            distance: 16,
        };
        server.send_to(&udp::encode(secret, &frame), from).unwrap();
        let sound = loop {
            match client.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                pomme_voice::client::Event::Sound(s) => break s,
                _ => {}
            }
        };
        let placed = v.plasmo_place(&ctx, sound).unwrap();
        assert_eq!(placed.sender, speaker);
        assert_eq!(placed.data, vec![1, 2, 3]);
        assert_eq!(placed.distance, Some(16.0));

        // An unknown source is asked about once.
        let unknown = Sound {
            channel: Uuid::from_u128(9),
            sender: Uuid::from_u128(9),
            seq: 0,
            data: vec![],
            distance: None,
            whisper: false,
            group: false,
            location: None,
            state: Some(0),
        };
        assert!(v.plasmo_place(&ctx, unknown.clone()).is_none());
        assert!(v.plasmo_place(&ctx, unknown).is_none());
        let asked = sent(&mut rx);
        assert_eq!(asked.iter().filter(|p| p[0] == 15).count(), 1);
    }
}
