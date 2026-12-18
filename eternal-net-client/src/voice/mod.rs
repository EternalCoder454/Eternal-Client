//! Eternal: proximity voice chat for servers running Simple Voice Chat (and
//! the integrated server). The game connection carries the `voicechat:*`
//! plugin messages; the audio travels over UDP (`pomme-voice`). Nothing
//! happens on a server that never answers `voicechat:request_secret`.

pub mod capture;
pub mod hud;
pub mod settings;

use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use eternal_audio::AudioEngine;
use eternal_audio::voice_out::VoiceChunk;
use eternal_game::net::sender::PacketSender;
use pomme_voice::client::{Event, Params, Sound, VoiceClient};
use pomme_voice::proto::{self, PlayerState, SecretMsg, channel};
use pomme_voice::receiver::SpeakerBank;
use uuid::Uuid;

use self::capture::{Capture, Shared, SourceKind};
pub use self::settings::{Mode, Settings};

/// How long a head icon stays after the last audio.
const SPEAKING_HOLD: Duration = Duration::from_millis(350);

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// No voice server answered (the usual case on a server without the mod).
    Unavailable,
    Connecting,
    Connected,
    Failed(String),
}

/// Where the game connection went.
#[derive(Clone, Debug, Default)]
struct Target {
    host: String,
}

pub struct Voice {
    pub settings: Settings,
    pub status: Status,
    target: Target,
    requested: bool,
    secret: Option<SecretMsg>,
    session: Option<VoiceClient>,
    /// A session being resolved and connected on a thread.
    pending: Option<crossbeam_channel::Receiver<Result<VoiceClient, String>>>,
    bank: SpeakerBank,
    pub states: HashMap<Uuid, PlayerState>,
    speaking: HashMap<Uuid, Instant>,
    capture: Option<Capture>,
    capture_kind: Option<SourceKind>,
    /// A fake microphone for tests, replacing the device.
    fake_mic: Option<SourceKind>,
    /// The speakers' playback sources go at the next frame (set on reset,
    /// which has no audio handle).
    clear_output: bool,
    sent_disabled: bool,
    pub test_mic: bool,
    loaded: bool,
    /// Sound frames received, for the harness.
    heard: u32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            status: Status::Unavailable,
            target: Target::default(),
            requested: false,
            secret: None,
            session: None,
            pending: None,
            bank: SpeakerBank::default(),
            states: HashMap::new(),
            speaking: HashMap::new(),
            capture: None,
            capture_kind: None,
            fake_mic: None,
            clear_output: false,
            sent_disabled: false,
            test_mic: false,
            loaded: false,
            heard: 0,
        }
    }
}

static VOICE: OnceLock<Mutex<Voice>> = OnceLock::new();
static INBOX: Mutex<Vec<(String, Vec<u8>)>> = Mutex::new(Vec::new());

/// Runs `f` on the voice state.
pub fn with<R>(f: impl FnOnce(&mut Voice) -> R) -> R {
    let mut guard = VOICE
        .get_or_init(|| Mutex::new(Voice::default()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !guard.loaded {
        guard.loaded = true;
        guard.settings = Settings::load();
        eternal_audio::voice_out::set_preferred_output(Some(guard.settings.output_device.clone()));
    }
    f(&mut guard)
}

/// The network thread's hand-off for a `voicechat:*` plugin message.
pub fn push_message(channel: &str, data: &[u8]) {
    if channel.starts_with("voicechat:") {
        let mut inbox = INBOX
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if inbox.len() < 4096 {
            inbox.push((channel.to_owned(), data.to_vec()));
        }
    }
}

/// A game connection is starting: forget the last session.
pub fn on_connect(transport: &crate::net::connection::Transport) {
    let target = match transport {
        crate::net::connection::Transport::Remote { server, .. } => Target {
            host: server.clone(),
        },
        crate::net::connection::Transport::Memory { .. }
        | crate::net::connection::Transport::Local { .. } => Target {
            host: "127.0.0.1".to_owned(),
        },
    };
    INBOX
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    with(|v| v.reset(target));
}

/// What `frame` needs from the game each frame.
pub struct FrameCtx<'a> {
    pub audio: &'a AudioEngine,
    pub sender: &'a PacketSender,
    pub entities: &'a eternal_game::entity::EntityStore,
    pub listener: glam::DVec3,
    pub ptt_held: bool,
    pub whisper: bool,
    /// The Voice tab is showing, so the microphone is live for its meter.
    pub settings_open: bool,
}

impl Voice {
    fn reset(&mut self, target: Target) {
        self.target = target;
        self.requested = false;
        self.secret = None;
        self.session = None;
        self.pending = None;
        self.bank = SpeakerBank::default();
        self.states.clear();
        self.speaking.clear();
        self.clear_output = true;
        self.sent_disabled = false;
        self.status = Status::Unavailable;
        if let Some(c) = &self.capture {
            *c.shared
                .tx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
    }

    pub fn save(&self) {
        self.settings.save();
    }

    pub fn talking(&self) -> bool {
        self.capture
            .as_ref()
            .is_some_and(|c| c.shared.talking.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// The microphone's level in dBFS, for the settings meter.
    pub fn mic_level_db(&self) -> f32 {
        self.capture
            .as_ref()
            .map_or(-100.0, |c| Shared::get_f32(&c.shared.level_bits))
    }

    pub fn mic_error(&self) -> Option<String> {
        self.capture.as_ref().and_then(|c| {
            c.shared
                .error
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        })
    }

    pub fn frames_captured(&self) -> u32 {
        self.capture.as_ref().map_or(0, |c| {
            c.shared.frames.load(std::sync::atomic::Ordering::Relaxed)
        })
    }

    pub fn speakers(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.speaking
            .iter()
            .filter(|(_, t)| t.elapsed() < SPEAKING_HOLD)
            .map(|(id, _)| *id)
    }

    /// The HUD's view of voice: `None` when there is nothing to show.
    pub fn hud_state(&self) -> Option<hud::HudState> {
        let live = self.status == Status::Connected;
        if !self.settings.enabled || !(live || self.test_mic) {
            return None;
        }
        Some(hud::HudState {
            muted: self.settings.muted,
            deafened: self.settings.deafened,
            talking: self.talking(),
            ptt: self.settings.mode == Mode::PushToTalk,
        })
    }

    pub fn toggle_mute(&mut self) {
        self.settings.muted = !self.settings.muted;
        self.save();
    }

    pub fn toggle_deafen(&mut self) {
        self.settings.deafened = !self.settings.deafened;
        self.save();
    }

    fn handle_message(&mut self, chan: &str, data: &[u8]) {
        match chan {
            channel::SECRET => match SecretMsg::decode(data) {
                Ok(secret) => self.start_session(secret),
                Err(e) => tracing::debug!("voice chat: bad secret message ({e})"),
            },
            channel::STATE => {
                if let Ok(state) = PlayerState::decode(data) {
                    self.states.insert(state.uuid, state);
                }
            }
            channel::STATES => {
                if let Ok(states) = proto::decode_states(data) {
                    self.states = states.into_iter().map(|s| (s.uuid, s)).collect();
                }
            }
            channel::REMOVE_STATE => {
                if let Ok(id) = proto::decode_remove_state(data) {
                    self.states.remove(&id);
                    self.speaking.remove(&id);
                    self.bank.forget(&id);
                }
            }
            _ => {}
        }
    }

    fn start_session(&mut self, secret: SecretMsg) {
        if !self.settings.enabled {
            return;
        }
        self.status = Status::Connecting;
        let target = self.target.clone();
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.pending = Some(rx);
        self.secret = Some(secret.clone());
        let spawned = std::thread::Builder::new()
            .name("Eternal voice connect".into())
            .spawn(move || {
                let _ = tx.send(connect(&target, &secret));
            });
        if spawned.is_err() {
            self.status = Status::Failed("could not start the voice connection".into());
        }
    }

    fn on_sound(&mut self, ctx: &FrameCtx, sound: Sound) {
        if self.settings.deafened || !self.settings.enabled {
            return;
        }
        let Some(decoded) = self.bank.on_sound(sound.sender, sound.seq, &sound.data) else {
            return;
        };
        if decoded.ended {
            self.speaking.remove(&sound.sender);
            return;
        }
        self.speaking.insert(sound.sender, Instant::now());
        self.heard += 1;
        let position = sound
            .location
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
            .or_else(|| {
                let e = ctx.entities.player_by_uuid(&sound.sender)?;
                Some([
                    e.position.x as f32,
                    e.position.y as f32 + 1.62,
                    e.position.z as f32,
                ])
            });
        let range = sound
            .distance
            .or_else(|| self.secret.as_ref().map(|s| s.distance as f32))
            .unwrap_or(48.0);
        ctx.audio.play_voice(VoiceChunk {
            key: sound.sender,
            pcm: decoded.pcm,
            position,
            max_distance: range,
            gain: self.settings.output_volume * self.settings.volume_of(&sound.sender),
        });
    }

    /// Once a frame: the plugin messages, the UDP session, the microphone.
    pub fn frame(&mut self, ctx: &FrameCtx) {
        if std::mem::take(&mut self.clear_output) {
            ctx.audio.clear_voice();
        }
        let messages = std::mem::take(
            &mut *INBOX
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for (chan, data) in messages {
            self.handle_message(&chan, &data);
        }
        if !self.requested {
            self.requested = true;
            if self.settings.enabled {
                // Bukkit-style servers deliver plugin messages only on
                // channels the client registered.
                let register = channel::REGISTER.join("\0").into_bytes();
                ctx.sender
                    .send(pomme_protocol::serverbound::GamePacket::CustomPayload {
                        id: "minecraft:register".into(),
                        data: register,
                    });
                ctx.sender
                    .send(pomme_protocol::serverbound::GamePacket::CustomPayload {
                        id: channel::REQUEST_SECRET.into(),
                        data: proto::encode_request_secret(proto::COMPATIBILITY_VERSION),
                    });
            }
        }
        if let Some(rx) = &self.pending
            && let Ok(result) = rx.try_recv()
        {
            self.pending = None;
            match result {
                Ok(client) => self.session = Some(client),
                Err(e) => self.status = Status::Failed(e),
            }
        }
        let mut lost = None;
        let mut sounds = Vec::new();
        if let Some(session) = &self.session {
            while let Ok(event) = session.events.try_recv() {
                match event {
                    Event::Connected => self.status = Status::Connected,
                    Event::Sound(s) => sounds.push(s),
                    Event::Lost(why) => lost = Some(why),
                }
            }
        }
        for s in sounds {
            self.on_sound(ctx, s);
        }
        if let Some(why) = lost {
            tracing::info!("voice chat: {why}");
            self.session = None;
            self.status = Status::Failed(why);
        }
        self.sync_capture(ctx);
        self.sync_deafen(ctx);
        self.play_loopback(ctx);
    }

    fn sync_deafen(&mut self, ctx: &FrameCtx) {
        let on = self.status == Status::Connected && self.settings.deafened;
        if self.status == Status::Connected && on != self.sent_disabled {
            self.sent_disabled = on;
            ctx.sender
                .send(pomme_protocol::serverbound::GamePacket::CustomPayload {
                    id: channel::UPDATE_STATE.into(),
                    data: proto::encode_update_state(on),
                });
        }
    }

    fn play_loopback(&mut self, ctx: &FrameCtx) {
        let Some(c) = &self.capture else { return };
        let frames = std::mem::take(
            &mut *c
                .shared
                .loop_frames
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        if !self.test_mic || self.settings.deafened {
            return;
        }
        for pcm in frames {
            ctx.audio.play_voice(VoiceChunk {
                key: Uuid::nil(),
                pcm,
                position: None,
                max_distance: 48.0,
                gain: self.settings.output_volume,
            });
        }
    }

    fn sync_capture(&mut self, ctx: &FrameCtx) {
        let want = self.settings.enabled
            && (self.status == Status::Connected || self.test_mic || ctx.settings_open);
        if !want {
            self.capture = None;
            self.capture_kind = None;
            return;
        }
        let kind = self
            .fake_mic
            .clone()
            .unwrap_or_else(|| SourceKind::Device(self.settings.input_device.clone()));
        if self.capture_kind.as_ref() != Some(&kind) {
            let codec = self
                .secret
                .as_ref()
                .map_or(pomme_voice::opus::Codec::Voip, |s| s.codec);
            self.capture = Some(Capture::start(kind.clone(), codec));
            self.capture_kind = Some(kind);
        }
        let Some(c) = &self.capture else { return };
        use std::sync::atomic::Ordering::Relaxed;
        let sh = &c.shared;
        sh.ptt.store(ctx.ptt_held, Relaxed);
        sh.whisper.store(ctx.whisper, Relaxed);
        sh.muted.store(self.settings.muted, Relaxed);
        sh.voice_activation
            .store(self.settings.mode == Mode::Voice, Relaxed);
        sh.loopback.store(self.test_mic, Relaxed);
        Shared::set_f32(&sh.threshold_bits, self.settings.threshold_db);
        Shared::set_f32(&sh.gain_bits, self.settings.mic_volume);
        *sh.tx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            self.session.as_ref().map(VoiceClient::sender);
    }
}

fn connect(target: &Target, secret: &SecretMsg) -> Result<VoiceClient, String> {
    let addr = resolve(target, secret).ok_or("the voice server's address did not resolve")?;
    VoiceClient::connect(Params {
        addr,
        player: secret.player,
        secret: secret.secret,
        keep_alive_ms: secret.keep_alive_ms.max(200) as u32,
    })
    .map_err(|e| e.to_string())
}

/// SVC's `voice_host`: empty for the game server's own host, or a host with
/// an optional port; the packet's port otherwise.
fn resolve(target: &Target, secret: &SecretMsg) -> Option<SocketAddr> {
    let (host, port) = split_host(if secret.voice_host.is_empty() {
        &target.host
    } else {
        &secret.voice_host
    });
    let port = if secret.voice_host.contains(':') && !secret.voice_host.ends_with(']') {
        port.unwrap_or(secret.server_port as u16)
    } else {
        secret.server_port as u16
    };
    (host.as_str(), port).to_socket_addrs().ok()?.next()
}

/// `host`, `host:port` or `[v6]:port`.
pub fn split_host(s: &str) -> (String, Option<u16>) {
    if let Some(rest) = s.strip_prefix('[')
        && let Some((host, tail)) = rest.split_once(']')
    {
        return (
            host.to_owned(),
            tail.strip_prefix(':').and_then(|p| p.parse().ok()),
        );
    }
    match s.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => match port.parse() {
            Ok(p) => (host.to_owned(), Some(p)),
            Err(_) => (s.to_owned(), None),
        },
        _ => (s.to_owned(), None),
    }
}

/// Keys the voice chat reads each frame.
pub struct Keys {
    pub ptt: bool,
    pub whisper: bool,
    pub mute_pressed: bool,
    pub deafen_pressed: bool,
}

pub fn poll_keys(input: &dyn eternal_input::input::InputQuery, live: bool) -> Keys {
    use eternal_input::input::Action;
    let held = |a: Action| {
        input
            .key_bindings()
            .inputs_for_action(a)
            .any(|k| input.input_pressed(k))
    };
    let tapped = |a: Action| {
        live && input
            .key_bindings()
            .inputs_for_action(a)
            .any(|k| input.input_just_pressed(k))
    };
    Keys {
        ptt: held(Action::VoicePushToTalk),
        whisper: held(Action::VoiceWhisper),
        mute_pressed: tapped(Action::VoiceMute),
        deafen_pressed: tapped(Action::VoiceDeafen),
    }
}

/// Draws the HUD icon and the speaking marks over players' heads.
pub fn build_hud(
    out: &mut Vec<eternal_render::renderer::pipelines::menu_overlay::MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    camera: Option<(glam::Mat4, glam::DVec3)>,
    head_of: &dyn Fn(&Uuid) -> Option<glam::DVec3>,
    width_of: &dyn Fn(&str, f32) -> f32,
) {
    with(|v| {
        if let Some(state) = v.hud_state()
            && v.settings.show_hud_icon
        {
            hud::build(out, state, sh, gs, width_of);
        }
        if !v.settings.show_head_icons || v.settings.deafened {
            return;
        }
        let Some((proj, cam)) = camera else { return };
        for id in v.speakers() {
            if let Some(head) = head_of(&id)
                && let Some((x, y)) = hud::project(proj, cam, head, sw, sh)
            {
                hud::push_speaking(out, x, y, gs);
            }
        }
    });
}

impl Voice {
    /// The harness's view, for `expect = { voice = "..." }` (a substring of
    /// this line).
    pub fn harness_report(&self) -> String {
        format!(
            "status={} heard={} talking={} captured={} states={} muted={} deafened={} test_mic={}",
            match &self.status {
                Status::Unavailable => "unavailable".to_owned(),
                Status::Connecting => "connecting".to_owned(),
                Status::Connected => "connected".to_owned(),
                Status::Failed(e) => format!("failed({e})"),
            },
            self.heard,
            self.talking(),
            self.frames_captured() > 0,
            self.states.len(),
            self.settings.muted,
            self.settings.deafened,
            self.test_mic,
        )
    }

    /// Harness `option = { voice = ... }`: `fake_mic` (a tone, voice
    /// activation), `fake_mic_ptt` (a tone, push to talk), `fake_mic_silent`,
    /// `test_mic` and `off`. Never opens a real device.
    pub fn apply_harness_option(&mut self, what: &str) -> Result<(), String> {
        let tone = SourceKind::Sine {
            hz: 440.0,
            amplitude: 0.5,
        };
        match what {
            "fake_mic" => {
                self.fake_mic = Some(tone);
                self.settings.mode = Mode::Voice;
            }
            "fake_mic_ptt" => {
                self.fake_mic = Some(tone);
                self.settings.mode = Mode::PushToTalk;
            }
            "fake_mic_silent" => self.fake_mic = Some(SourceKind::Silence),
            "test_mic" => self.test_mic = true,
            "off" => {
                self.settings.enabled = false;
                self.test_mic = false;
            }
            "mute" => self.settings.muted = true,
            other => return Err(format!("unknown voice option {other:?}")),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_forms() {
        assert_eq!(
            split_host("mc.example.com"),
            ("mc.example.com".into(), None)
        );
        assert_eq!(
            split_host("mc.example.com:25565"),
            ("mc.example.com".into(), Some(25565))
        );
        assert_eq!(split_host("[::1]:24454"), ("::1".into(), Some(24454)));
        assert_eq!(split_host("::1"), ("::1".into(), None));
    }

    #[test]
    fn voice_host_chooses_the_address() {
        let secret = |host: &str, port: i32| SecretMsg {
            secret: [0; 16],
            server_port: port,
            player: Uuid::nil(),
            codec: pomme_voice::opus::Codec::Voip,
            mtu: 1024,
            distance: 48.0,
            keep_alive_ms: 1000,
            groups_enabled: false,
            voice_host: host.into(),
            allow_recording: false,
        };
        let target = Target {
            host: "127.0.0.1:25565".into(),
        };
        assert_eq!(
            resolve(&target, &secret("", 24454)),
            Some("127.0.0.1:24454".parse().unwrap())
        );
        assert_eq!(
            resolve(&target, &secret("127.0.0.2:30000", 24454)),
            Some("127.0.0.2:30000".parse().unwrap())
        );
    }
}
