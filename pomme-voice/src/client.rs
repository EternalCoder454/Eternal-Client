//! The UDP half of a voice session: authenticate with the secret, keep the
//! session alive, send Mic packets and report what the server sends.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TryRecvError};
use uuid::Uuid;

use crate::crypto::SECRET_LEN;
use crate::proto::{self, Packet};

#[derive(Clone, Debug)]
pub struct Params {
    pub addr: SocketAddr,
    pub player: Uuid,
    pub secret: [u8; SECRET_LEN],
    pub keep_alive_ms: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The server accepted the secret.
    Connected,
    Sound(Sound),
    /// The session ended: no answer, or the server went quiet.
    Lost(String),
    /// Eternal: Plasmo ends a stretch of speech over the game connection,
    /// not UDP; the session asks the game to send it, with the last frame's
    /// sequence number and distance.
    SpeechEnded {
        seq: i64,
        distance: i16,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// Eternal: the audio stream: sequence numbers and the decoder belong
    /// to it. A player's voice uses their id; add-ons (music, several sounds
    /// at once) send other streams for the same sender.
    pub channel: Uuid,
    pub sender: Uuid,
    pub seq: i64,
    pub data: Vec<u8>,
    /// The distance this voice carries, when the server says.
    pub distance: Option<f32>,
    pub whisper: bool,
    pub group: bool,
    pub location: Option<[f64; 3]>,
    /// Eternal: Plasmo's source state; a change means the source's info
    /// changed and is asked for again. `None` for Simple Voice Chat.
    pub state: Option<u8>,
}

pub(crate) enum Cmd {
    Send(Packet),
    Stop,
}

/// A cloneable handle for sending packets from another thread.
#[derive(Clone)]
pub struct PacketTx(Sender<Cmd>);

impl PacketTx {
    pub fn send(&self, packet: Packet) {
        let _ = self.0.send(Cmd::Send(packet));
    }
}

pub struct VoiceClient {
    cmd: Sender<Cmd>,
    pub events: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

const AUTH_RETRY: Duration = Duration::from_millis(500);
const AUTH_GIVE_UP: Duration = Duration::from_secs(10);

impl VoiceClient {
    pub fn connect(params: Params) -> io::Result<Self> {
        let bind: SocketAddr = if params.addr.is_ipv4() {
            "0.0.0.0:0".parse().expect("literal")
        } else {
            "[::]:0".parse().expect("literal")
        };
        let socket = UdpSocket::bind(bind)?;
        socket.connect(params.addr)?;
        socket.set_read_timeout(Some(Duration::from_millis(5)))?;
        let (cmd, cmd_rx) = crossbeam_channel::unbounded();
        let (event_tx, events) = crossbeam_channel::unbounded();
        let thread = std::thread::Builder::new()
            .name("Eternal voice net".into())
            .spawn(move || run(params, socket, cmd_rx, event_tx))?;
        Ok(Self {
            cmd,
            events,
            thread: Some(thread),
        })
    }

    /// Eternal: a session run by another protocol's loop (Plasmo), taking
    /// the same Mic packets and reporting the same events.
    pub(crate) fn spawn(
        name: &str,
        run: impl FnOnce(Receiver<Cmd>, Sender<Event>) + Send + 'static,
    ) -> io::Result<Self> {
        let (cmd, cmd_rx) = crossbeam_channel::unbounded();
        let (event_tx, events) = crossbeam_channel::unbounded();
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || run(cmd_rx, event_tx))?;
        Ok(Self {
            cmd,
            events,
            thread: Some(thread),
        })
    }

    pub fn send(&self, packet: Packet) {
        let _ = self.cmd.send(Cmd::Send(packet));
    }

    pub fn sender(&self) -> PacketTx {
        PacketTx(self.cmd.clone())
    }

    pub fn stop(&mut self) {
        let _ = self.cmd.send(Cmd::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for VoiceClient {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(params: Params, socket: UdpSocket, cmds: Receiver<Cmd>, events: Sender<Event>) {
    let seal = |p: &Packet| proto::seal_to_server(params.player, &params.secret, p);
    let started = Instant::now();
    let mut last_auth: Option<Instant> = None;
    let mut connected = false;
    // Eternal: version 21's connection check, resent each second until the
    // server acks it (SVC's client does the same).
    let mut check: Option<Packet> = None;
    let mut last_check = Instant::now();
    let mut last_keep_alive = Instant::now();
    let mut last_heard = Instant::now();
    let keep_alive = Duration::from_millis(u64::from(params.keep_alive_ms.clamp(200, 10_000)));
    let silence_limit = (keep_alive * 10).max(Duration::from_secs(10));
    let mut buf = vec![0u8; 4096];
    loop {
        loop {
            match cmds.try_recv() {
                Ok(Cmd::Send(p)) if connected => {
                    let _ = socket.send(&seal(&p));
                }
                Ok(Cmd::Send(_)) => {}
                Ok(Cmd::Stop) | Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => break,
            }
        }
        if !connected {
            if started.elapsed() > AUTH_GIVE_UP {
                let _ = events.send(Event::Lost("the voice server did not answer".into()));
                return;
            }
            if last_auth.is_none_or(|t| t.elapsed() >= AUTH_RETRY) {
                last_auth = Some(Instant::now());
                let _ = socket.send(&seal(&Packet::Authenticate {
                    player: params.player,
                    secret: params.secret,
                }));
            }
        } else {
            if let Some(packet) = &check
                && last_check.elapsed() >= AUTH_RETRY
            {
                last_check = Instant::now();
                let _ = socket.send(&seal(packet));
            }
            if last_keep_alive.elapsed() >= keep_alive {
                last_keep_alive = Instant::now();
                let _ = socket.send(&seal(&Packet::KeepAlive));
            }
            if last_heard.elapsed() > silence_limit {
                let _ = events.send(Event::Lost("the voice server went quiet".into()));
                return;
            }
        }
        let n = match socket.recv(&mut buf) {
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            // ICMP "port unreachable" surfaces as a reset on some systems;
            // the auth timeout reports it.
            Err(_) => continue,
        };
        let Ok(body) = proto::open_header_from_server(&buf[..n]) else {
            continue;
        };
        let Some(packet) = proto::open_packet(&params.secret, &body) else {
            continue;
        };
        last_heard = Instant::now();
        match packet {
            Packet::AuthenticateAck { nonce } if !connected => {
                connected = true;
                last_keep_alive = Instant::now();
                let packet = Packet::ConnectionCheck {
                    check: nonce.map(|n| (params.player, n)),
                };
                let _ = socket.send(&seal(&packet));
                last_check = Instant::now();
                check = Some(packet);
                let _ = events.send(Event::Connected);
            }
            Packet::ConnectionCheckAck => check = None,
            // Eternal: the server's keep-alive is answered, as SVC's client
            // does; ours on a timer alone let 21's server time us out.
            Packet::KeepAlive => {
                let _ = socket.send(&seal(&Packet::KeepAlive));
            }
            Packet::PlayerSound {
                channel,
                sender,
                data,
                seq,
                distance,
                whisper,
                ..
            } => {
                let _ = events.send(Event::Sound(Sound {
                    channel,
                    sender,
                    seq,
                    data,
                    distance: Some(distance),
                    whisper,
                    group: false,
                    location: None,
                    state: None,
                }));
            }
            Packet::GroupSound {
                channel,
                sender,
                data,
                seq,
                ..
            } => {
                let _ = events.send(Event::Sound(Sound {
                    channel,
                    sender,
                    seq,
                    data,
                    distance: None,
                    whisper: false,
                    group: true,
                    location: None,
                    state: None,
                }));
            }
            Packet::LocationSound {
                channel,
                sender,
                location,
                data,
                seq,
                distance,
                ..
            } => {
                let _ = events.send(Event::Sound(Sound {
                    channel,
                    sender,
                    seq,
                    data,
                    distance: Some(distance),
                    whisper: false,
                    group: false,
                    location: Some(location),
                    state: None,
                }));
            }
            Packet::Ping { id, timestamp } => {
                let _ = socket.send(&seal(&Packet::Ping { id, timestamp }));
            }
            _ => {}
        }
    }
}
