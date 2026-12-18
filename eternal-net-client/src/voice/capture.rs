//! Eternal: the microphone thread. Reads 20 ms frames from a source (a real
//! OpenAL capture device, or a fake one under test), applies the mic volume,
//! gates them (push-to-talk or voice activation), Opus-encodes them and hands
//! the Mic packets to the voice session.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pomme_voice::FRAME_SAMPLES;
use pomme_voice::client::PacketTx;
use pomme_voice::gate::{Activation, Gate, Transmitter, level_db};
use pomme_voice::opus::Codec;
use pomme_voice::source::{AudioSource, SilenceSource, SineSource};

/// What feeds the microphone thread.
#[derive(Clone, Debug, PartialEq)]
pub enum SourceKind {
    /// A capture device by name; empty is the default.
    Device(String),
    /// A tone, for tests (never opens a device).
    Sine {
        hz: f64,
        amplitude: f64,
    },
    Silence,
}

#[derive(Default)]
pub struct Shared {
    pub ptt: AtomicBool,
    pub muted: AtomicBool,
    pub whisper: AtomicBool,
    pub voice_activation: AtomicBool,
    pub threshold_bits: AtomicU32,
    pub gain_bits: AtomicU32,
    pub level_bits: AtomicU32,
    pub talking: AtomicBool,
    pub loopback: AtomicBool,
    /// The live voice session's sender, when connected.
    pub tx: Mutex<Option<PacketTx>>,
    /// Frames to play back to the player in the microphone test.
    pub loop_frames: Mutex<Vec<Vec<i16>>>,
    pub error: Mutex<Option<String>>,
    pub frames: AtomicU32,
}

impl Shared {
    pub fn set_f32(slot: &AtomicU32, v: f32) {
        slot.store(v.to_bits(), Ordering::Relaxed);
    }
    pub fn get_f32(slot: &AtomicU32) -> f32 {
        f32::from_bits(slot.load(Ordering::Relaxed))
    }
}

pub struct Capture {
    pub shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Capture {
    pub fn start(kind: SourceKind, codec: Codec) -> Self {
        let shared = Arc::new(Shared::default());
        Shared::set_f32(&shared.level_bits, -100.0);
        Shared::set_f32(&shared.gain_bits, 1.0);
        let stop = Arc::new(AtomicBool::new(false));
        let (s, st) = (Arc::clone(&shared), Arc::clone(&stop));
        let thread = std::thread::Builder::new()
            .name("Eternal voice mic".into())
            .spawn(move || run(kind, codec, &s, &st))
            .ok();
        Self {
            shared,
            stop,
            thread,
        }
    }
}

impl Drop for Capture {
    /// Eternal: waits a moment for the mic to close, so reopening the same
    /// device finds it free, but no longer: this runs on the frame thread,
    /// and a capture thread stuck opening a bad driver froze the game. One
    /// that doesn't stop in time finishes on its own.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let Some(thread) = self.thread.take() else {
            return;
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while !thread.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if thread.is_finished() {
            let _ = thread.join();
        } else {
            tracing::warn!("The microphone is slow to close; leaving it to finish");
        }
    }
}

fn open(kind: &SourceKind) -> Result<Box<dyn AudioSource>, String> {
    Ok(match kind {
        SourceKind::Sine { hz, amplitude } => Box::new(SineSource::new(*hz, *amplitude)),
        SourceKind::Silence => Box::new(SilenceSource),
        SourceKind::Device(name) => {
            Box::new(eternal_audio::voice_capture::OpenAlCapture::open(name)?)
        }
    })
}

/// Eternal: opens the microphone, trying again every 5 s while there is
/// none (plugged in later) until `stop`; the error shows meanwhile.
fn open_waiting(
    kind: &SourceKind,
    shared: &Shared,
    stop: &AtomicBool,
) -> Option<Box<dyn AudioSource>> {
    let mut logged = false;
    loop {
        match open(kind) {
            Ok(source) => {
                if logged {
                    tracing::info!("voice chat: a microphone opened");
                }
                *shared
                    .error
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                return Some(source);
            }
            Err(e) => {
                if !logged {
                    tracing::info!("voice chat: no microphone ({e}); trying again every 5 seconds");
                    logged = true;
                }
                *shared
                    .error
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(e);
            }
        }
        for _ in 0..50 {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn run(kind: SourceKind, codec: Codec, shared: &Shared, stop: &AtomicBool) {
    let Some(mut source) = open_waiting(&kind, shared, stop) else {
        return;
    };
    let synthetic = !matches!(kind, SourceKind::Device(_));
    let mut tx = match Transmitter::new(codec, Gate::new(Activation::PushToTalk, -50.0)) {
        Ok(t) => t,
        Err(e) => {
            *shared
                .error
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(e.to_string());
            return;
        }
    };
    let mut frame = vec![0i16; FRAME_SAMPLES];
    let mut filled = 0;
    let mut last_samples = std::time::Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let n = source.read(&mut frame[filled..]);
        filled += n;
        if n > 0 {
            last_samples = std::time::Instant::now();
        } else if !synthetic
            && last_samples.elapsed() > Duration::from_secs(1)
            && !source.connected()
        {
            // Eternal: an unplugged microphone returned nothing forever.
            tracing::info!("voice chat: the microphone was disconnected");
            *shared
                .error
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some("the microphone was disconnected".to_owned());
            drop(source);
            let Some(reopened) = open_waiting(&kind, shared, stop) else {
                return;
            };
            source = reopened;
            filled = 0;
            last_samples = std::time::Instant::now();
            continue;
        }
        if filled < FRAME_SAMPLES {
            std::thread::sleep(Duration::from_millis(if synthetic { 20 } else { 4 }));
            continue;
        }
        filled = 0;
        let gain = Shared::get_f32(&shared.gain_bits);
        if (gain - 1.0).abs() > 1e-3 {
            for s in &mut frame {
                *s = (f32::from(*s) * gain).clamp(-32768.0, 32767.0) as i16;
            }
        }
        Shared::set_f32(&shared.level_bits, level_db(&frame));
        shared.frames.fetch_add(1, Ordering::Relaxed);
        tx.gate.mode = if shared.voice_activation.load(Ordering::Relaxed) {
            Activation::Voice
        } else {
            Activation::PushToTalk
        };
        tx.gate.threshold_db = Shared::get_f32(&shared.threshold_bits);
        let ptt = shared.ptt.load(Ordering::Relaxed);
        let muted = shared.muted.load(Ordering::Relaxed);
        let whisper = shared.whisper.load(Ordering::Relaxed);
        let packet = tx.step(&frame, ptt, muted, whisper);
        shared.talking.store(tx.talking(), Ordering::Relaxed);
        if tx.talking() && shared.loopback.load(Ordering::Relaxed) {
            let mut q = shared
                .loop_frames
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if q.len() < 10 {
                q.push(frame.clone());
            }
        }
        if let Some(packet) = packet
            && let Some(sender) = shared
                .tx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
        {
            sender.send(packet);
        }
        if synthetic {
            std::thread::sleep(Duration::from_millis(18));
        }
    }
}
