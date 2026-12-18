//! Plasmo Voice's UDP half: every datagram is a header (magic, type, the
//! connection's secret, a timestamp) and a body. The client first pings with
//! the secret so the server learns its address, answers the server's pings,
//! sends microphone frames as player audio and receives source audio. Only
//! the Opus frame inside an audio packet is encrypted.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender, TryRecvError};
use uuid::Uuid;

use super::crypto::AudioKey;
use super::wire::{In, Out, Res, WireError};
use crate::client::{Cmd, Event, Sound, VoiceClient};
use crate::proto::Packet;

pub const MAGIC: i32 = 0x4E90_04E9;

const PING: u8 = 1;
const PLAYER_AUDIO: u8 = 2;
const SOURCE_AUDIO: u8 = 3;

/// What the session needs from the game connection's handshake.
#[derive(Clone, Debug)]
pub struct Params {
    pub addr: SocketAddr,
    /// The address as the client names it, sent in its registration pings.
    pub host: String,
    pub secret: Uuid,
    /// Set once the server's Config arrives. Plasmo sends Config only after
    /// the first ping registers the client, so the session starts without
    /// it; until then microphone frames are dropped and sources wait.
    pub talk: Arc<Mutex<Option<Talk>>>,
}

/// How the microphone talks, from the server's Config.
#[derive(Clone, Debug)]
pub struct Talk {
    /// Absent: the server sent no encryption, so audio goes in the clear.
    pub key: Option<AudioKey>,
    /// The activation the microphone talks through (proximity).
    pub activation: Uuid,
    /// The distance sent with each frame, in blocks.
    pub distance: i16,
    /// The activation's nearest listed distance below `distance`, for
    /// whispering; `None` whispers at the normal distance.
    pub whisper_distance: Option<i16>,
}

/// One datagram, decoded.
#[derive(Clone, Debug, PartialEq)]
pub enum Datagram {
    Ping {
        time: i64,
        /// The client's registration pings name the server it dials.
        server: Option<(String, u16)>,
    },
    PlayerAudio {
        seq: i64,
        data: Vec<u8>,
        activation: Uuid,
        distance: i16,
        stereo: bool,
    },
    SourceAudio {
        seq: i64,
        data: Vec<u8>,
        source: Uuid,
        state: u8,
        distance: i16,
    },
    Other(u8),
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub fn encode(secret: Uuid, datagram: &Datagram) -> Vec<u8> {
    let mut o = Out::new();
    let kind = match datagram {
        Datagram::Ping { .. } => PING,
        Datagram::PlayerAudio { .. } => PLAYER_AUDIO,
        Datagram::SourceAudio { .. } => SOURCE_AUDIO,
        Datagram::Other(t) => *t,
    };
    o.i32(MAGIC).u8(kind).uuid(secret).i64(now_ms());
    match datagram {
        Datagram::Ping { time, server } => {
            o.i64(*time);
            if let Some((host, port)) = server {
                o.utf(host).u16(*port);
            }
        }
        Datagram::PlayerAudio {
            seq,
            data,
            activation,
            distance,
            stereo,
        } => {
            o.i64(*seq)
                .bytes(data)
                .uuid(*activation)
                .i16(*distance)
                .bool(*stereo);
        }
        Datagram::SourceAudio {
            seq,
            data,
            source,
            state,
            distance,
        } => {
            o.i64(*seq)
                .bytes(data)
                .uuid(*source)
                .u8(*state)
                .i16(*distance);
        }
        Datagram::Other(_) => {}
    }
    o.0
}

/// The secret a datagram carries and its body.
pub fn decode(b: &[u8]) -> Res<(Uuid, Datagram)> {
    let mut r = In::new(b);
    if r.i32()? != MAGIC {
        return Err(WireError::Invalid("magic"));
    }
    let kind = r.u8()?;
    let secret = r.uuid()?;
    let _timestamp = r.i64()?;
    let datagram = match kind {
        PING => Datagram::Ping {
            time: r.i64()?,
            server: None,
        },
        PLAYER_AUDIO => Datagram::PlayerAudio {
            seq: r.i64()?,
            data: r.bytes()?,
            activation: r.uuid()?,
            distance: r.i16()?,
            stereo: r.remaining() > 0 && r.bool()?,
        },
        SOURCE_AUDIO => Datagram::SourceAudio {
            seq: r.i64()?,
            data: r.bytes()?,
            source: r.uuid()?,
            state: r.u8()?,
            distance: r.i16()?,
        },
        other => Datagram::Other(other),
    };
    Ok((secret, datagram))
}

/// Until the server pings back, the client pings each second; past this it
/// gives up.
const CONNECT_GIVE_UP: Duration = Duration::from_secs(15);
const PING_EVERY: Duration = Duration::from_secs(1);
/// Plasmo's server pings every few seconds; this long without one ends the
/// session.
const SILENCE_LIMIT: Duration = Duration::from_secs(30);

pub fn connect(params: Params) -> io::Result<VoiceClient> {
    let bind: SocketAddr = if params.addr.is_ipv4() {
        "0.0.0.0:0".parse().expect("literal")
    } else {
        "[::]:0".parse().expect("literal")
    };
    let socket = UdpSocket::bind(bind)?;
    socket.connect(params.addr)?;
    socket.set_read_timeout(Some(Duration::from_millis(5)))?;
    VoiceClient::spawn("Eternal Plasmo voice net", move |cmds, events| {
        run(&params, &socket, &cmds, &events);
    })
}

fn run(params: &Params, socket: &UdpSocket, cmds: &Receiver<Cmd>, events: &Sender<Event>) {
    let send = |d: &Datagram| {
        let _ = socket.send(&encode(params.secret, d));
    };
    let talk = || {
        params
            .talk
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    };
    let started = Instant::now();
    let mut connected = false;
    // Plasmo's sequence numbers start at 1 and only go up for an
    // activation; the capture's own count restarts with the microphone.
    let mut seq = 0i64;
    let mut last_distance = 0i16;
    let mut last_ping = None::<Instant>;
    let mut last_heard = Instant::now();
    let mut buf = vec![0u8; 4096];
    loop {
        loop {
            match cmds.try_recv() {
                Ok(Cmd::Send(Packet::Mic { data, whisper, .. })) if connected => {
                    let Some(talk) = talk() else { continue };
                    if data.is_empty() {
                        if seq > 0 {
                            let _ = events.send(Event::SpeechEnded {
                                seq,
                                distance: last_distance,
                            });
                        }
                        continue;
                    }
                    let data = match &talk.key {
                        Some(key) => key.encrypt(&data),
                        None => data,
                    };
                    let distance = if whisper {
                        talk.whisper_distance.unwrap_or(talk.distance)
                    } else {
                        talk.distance
                    };
                    seq += 1;
                    last_distance = distance;
                    send(&Datagram::PlayerAudio {
                        seq,
                        data,
                        activation: talk.activation,
                        distance,
                        stereo: false,
                    });
                }
                Ok(Cmd::Send(_)) => {}
                Ok(Cmd::Stop) | Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => break,
            }
        }
        if !connected {
            if started.elapsed() > CONNECT_GIVE_UP {
                let _ = events.send(Event::Lost("the voice server did not answer".into()));
                return;
            }
            if last_ping.is_none_or(|t| t.elapsed() >= PING_EVERY) {
                last_ping = Some(Instant::now());
                send(&Datagram::Ping {
                    time: now_ms(),
                    server: Some((params.host.clone(), params.addr.port())),
                });
            }
        } else if last_heard.elapsed() > SILENCE_LIMIT {
            let _ = events.send(Event::Lost("the voice server went quiet".into()));
            return;
        }
        let n = match socket.recv(&mut buf) {
            Ok(n) => n,
            Err(_) => continue,
        };
        let Ok((secret, datagram)) = decode(&buf[..n]) else {
            continue;
        };
        if secret != params.secret {
            continue;
        }
        last_heard = Instant::now();
        if !connected {
            connected = true;
            let _ = events.send(Event::Connected);
        }
        match datagram {
            Datagram::Ping { time, .. } => send(&Datagram::Ping { time, server: None }),
            Datagram::SourceAudio {
                seq,
                data,
                source,
                state,
                distance,
            } => {
                let Some(talk) = talk() else { continue };
                let data = match &talk.key {
                    Some(key) => match key.decrypt(&data) {
                        Some(d) => d,
                        None => continue,
                    },
                    None => data,
                };
                let _ = events.send(Event::Sound(Sound {
                    channel: source,
                    sender: source,
                    seq,
                    data,
                    distance: Some(f32::from(distance.max(0))),
                    whisper: false,
                    group: false,
                    location: None,
                    state: Some(state),
                }));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_audio_layout() {
        let secret = Uuid::from_u128(0xABCD);
        let d = Datagram::PlayerAudio {
            seq: 5,
            data: vec![1, 2, 3],
            activation: Uuid::from_u128(7),
            distance: 16,
            stereo: false,
        };
        let b = encode(secret, &d);
        assert_eq!(&b[..4], &MAGIC.to_be_bytes());
        assert_eq!(b[4], PLAYER_AUDIO);
        assert_eq!(&b[5..21], secret.as_bytes());
        // Timestamp at 21..29, then the body.
        assert_eq!(&b[29..37], &5i64.to_be_bytes());
        assert_eq!(&b[37..41], &3i32.to_be_bytes());
        assert_eq!(decode(&b), Ok((secret, d)));
        assert!(decode(&[0, 0, 0, 0]).is_err());
    }

    /// A fake Plasmo server: it answers the first ping, then sends one
    /// encrypted source frame back; the session reports it decrypted.
    #[test]
    fn session_pings_then_hears_a_source() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let secret = Uuid::from_u128(42);
        let key = AudioKey([9; 16]);
        let talk = Arc::new(Mutex::new(None));
        let client = connect(Params {
            addr: server.local_addr().unwrap(),
            host: "127.0.0.1".into(),
            secret,
            talk: talk.clone(),
        })
        .unwrap();
        let mut buf = [0u8; 2048];
        let (n, from) = server.recv_from(&mut buf).unwrap();
        let (got, ping) = decode(&buf[..n]).unwrap();
        assert_eq!(got, secret);
        assert!(matches!(ping, Datagram::Ping { .. }));
        // The registration ping comes before any Config: the server sends
        // Config only once the ping has registered the client.
        *talk.lock().unwrap() = Some(Talk {
            key: Some(key),
            activation: Uuid::from_u128(1),
            distance: 16,
            whisper_distance: None,
        });
        let source = Uuid::from_u128(99);
        let frame = Datagram::SourceAudio {
            seq: 3,
            data: key.encrypt(&[4, 5, 6]),
            source,
            state: 1,
            distance: 16,
        };
        server.send_to(&encode(secret, &frame), from).unwrap();
        assert_eq!(
            client.events.recv_timeout(Duration::from_secs(5)),
            Ok(Event::Connected)
        );
        match client.events.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::Sound(s)) => {
                assert_eq!((s.channel, s.seq, s.data), (source, 3, vec![4, 5, 6]));
                assert_eq!(s.distance, Some(16.0));
            }
            other => panic!("{other:?}"),
        }
        // The microphone's frames go out encrypted with the activation.
        client.send(Packet::Mic {
            data: vec![7, 7],
            seq: 0,
            whisper: false,
        });
        loop {
            let (n, _) = server.recv_from(&mut buf).unwrap();
            if let Ok((
                _,
                Datagram::PlayerAudio {
                    data,
                    activation,
                    seq,
                    ..
                },
            )) = decode(&buf[..n])
            {
                assert_eq!(activation, Uuid::from_u128(1));
                assert_eq!(seq, 1, "Plasmo counts from 1");
                assert_eq!(key.decrypt(&data), Some(vec![7, 7]));
                break;
            }
        }
    }
}
