//! Eternal: proximity voice chat playback. Each speaker gets one streaming
//! OpenAL source in the shared context, fed 20 ms frames of decoded PCM and
//! positioned at the speaking player, so voices pan and fade with distance.

use std::collections::{HashMap, VecDeque};
use std::ffi::CString;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::decoder::PcmFormat;
use super::openal::{Buffer, Context, Source, SourceState};

/// Decoded voice for one speaker.
#[derive(Debug)]
pub struct VoiceChunk {
    pub key: Uuid,
    pub pcm: Vec<i16>,
    /// World position of the speaker's head; `None` plays it centred (the
    /// microphone test, or a speaker the client has no entity for).
    pub position: Option<[f32; 3]>,
    /// Distance at which the voice falls to silence.
    pub max_distance: f32,
    pub gain: f32,
}

struct Speaker {
    source: Source,
    queued: VecDeque<Buffer>,
    last_chunk: Instant,
}

#[derive(Default)]
pub struct VoiceOut {
    speakers: HashMap<Uuid, Speaker>,
}

/// Frames held before a source starts, to ride out network jitter.
const PREBUFFER: usize = 3;
/// Past this many queued frames the oldest audio is dropped to bound latency.
const MAX_QUEUED: usize = 15;
const IDLE_DROP: Duration = Duration::from_secs(2);
const FORMAT: PcmFormat = PcmFormat {
    channels: 1,
    sample_rate: 48_000,
};

impl VoiceOut {
    pub fn play(&mut self, context: &Context, chunk: VoiceChunk) {
        if chunk.pcm.is_empty() {
            return;
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.speakers.entry(chunk.key) {
            let source = match context.create_source() {
                Ok(source) => source,
                Err(e) => {
                    tracing::debug!("no source for voice chat: {e}");
                    return;
                }
            };
            e.insert(Speaker {
                source,
                queued: VecDeque::new(),
                last_chunk: Instant::now(),
            });
        }
        let speaker = self.speakers.get_mut(&chunk.key).expect("inserted above");
        speaker.last_chunk = Instant::now();
        let (position, relative, attenuation) = match chunk.position {
            Some(p) => (p, false, Some(chunk.max_distance.max(1.0))),
            None => ([0.0; 3], true, None),
        };
        let configured =
            speaker
                .source
                .configure(chunk.gain, 1.0, position, relative, false, attenuation);
        if let Err(e) = configured {
            tracing::debug!("voice source setup failed: {e}");
        }
        let _ = speaker.source.remove_processed(&mut speaker.queued);
        if speaker.queued.len() >= MAX_QUEUED {
            let _ = speaker.source.clear_queue(&mut speaker.queued);
        }
        let buffer = match context.create_buffer(FORMAT, &chunk.pcm) {
            Ok(buffer) => buffer,
            Err(e) => {
                tracing::debug!("voice buffer failed: {e}");
                return;
            }
        };
        if speaker.source.queue_buffer(&buffer).is_err() {
            return;
        }
        speaker.queued.push_back(buffer);
        let playing = matches!(speaker.source.state(), Ok(SourceState::Playing));
        if !playing && speaker.queued.len() >= PREBUFFER {
            let _ = speaker.source.play();
        }
    }

    /// Frees buffers OpenAL has played and sources whose speaker went quiet.
    pub fn tick(&mut self) {
        self.speakers.retain(|_, speaker| {
            let _ = speaker.source.remove_processed(&mut speaker.queued);
            !(speaker.queued.is_empty() && speaker.last_chunk.elapsed() > IDLE_DROP)
        });
    }

    pub fn clear(&mut self) {
        self.speakers.clear();
    }
}

static OUTPUT_DEVICE: Mutex<Option<String>> = Mutex::new(None);
/// Eternal: set when the chosen device changes, for the sound thread to move
/// playback to it.
static OUTPUT_CHANGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The playback device voice settings chose; `None` is the system default.
/// The sound thread moves playback to it at once where OpenAL can.
pub fn set_preferred_output(name: Option<String>) {
    let name = name.filter(|n| !n.is_empty());
    let mut device = OUTPUT_DEVICE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *device != name {
        *device = name;
        OUTPUT_CHANGED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Whether the chosen device changed since the last call.
pub fn take_output_changed() -> bool {
    OUTPUT_CHANGED.swap(false, std::sync::atomic::Ordering::Relaxed)
}

pub fn preferred_output() -> Option<CString> {
    OUTPUT_DEVICE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .and_then(|n| CString::new(n).ok())
}
