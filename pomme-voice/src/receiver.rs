//! Per-speaker Opus decoding with sequence handling: late or duplicate
//! packets are dropped, a short gap is concealed, and an empty packet (the
//! sender released the key) resets the speaker.

use std::collections::HashMap;

use uuid::Uuid;

use crate::opus::Decoder;

pub struct Decoded {
    pub pcm: Vec<i16>,
    /// The speaker stopped talking with this packet.
    pub ended: bool,
}

struct Speaker {
    decoder: Decoder,
    last_seq: Option<i64>,
    /// Eternal: the last packet's arrival, for [`SpeakerBank::prune`].
    heard: std::time::Instant,
}

/// Eternal: a speaker silent this long gives its decoder back; a new
/// packet makes a fresh one (as after a key release).
const IDLE: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Default)]
pub struct SpeakerBank {
    speakers: HashMap<Uuid, Speaker>,
}

/// Frames concealed for a gap, beyond which the audio just resumes.
const MAX_CONCEAL: i64 = 3;

impl SpeakerBank {
    pub fn on_sound(&mut self, sender: Uuid, seq: i64, data: &[u8]) -> Option<Decoded> {
        // Eternal: checked as new speakers come, so no timer is needed.
        if self.speakers.len() >= 16 && !self.speakers.contains_key(&sender) {
            self.prune();
        }
        let sp = match self.speakers.entry(sender) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(Speaker {
                decoder: Decoder::new().ok()?,
                last_seq: None,
                heard: std::time::Instant::now(),
            }),
        };
        sp.heard = std::time::Instant::now();
        if data.is_empty() {
            sp.last_seq = None;
            return Some(Decoded {
                pcm: Vec::new(),
                ended: true,
            });
        }
        let mut pcm = Vec::new();
        if let Some(last) = sp.last_seq {
            if seq <= last {
                return None;
            }
            // Eternal: a server's sequence numbers are any i64; a jump from
            // a negative one overflowed (a debug-build panic).
            let gap = seq.saturating_sub(last).saturating_sub(1);
            if (1..=MAX_CONCEAL).contains(&gap) {
                for _ in 0..gap {
                    if let Ok(frame) = sp.decoder.decode(&[]) {
                        pcm.extend(frame);
                    }
                }
            }
        }
        sp.last_seq = Some(seq);
        pcm.extend(sp.decoder.decode(data).ok()?);
        Some(Decoded { pcm, ended: false })
    }

    pub fn forget(&mut self, sender: &Uuid) {
        self.speakers.remove(sender);
    }

    /// Eternal: drops speakers silent for [`IDLE`]. Audio plugins that send
    /// from a new random id per sound (or per player join) kept a decoder
    /// for each until the next connection.
    pub fn prune(&mut self) {
        self.speakers.retain(|_, sp| sp.heard.elapsed() < IDLE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FRAME_SAMPLES;
    use crate::opus::{Codec, Encoder};
    use crate::source::{AudioSource, SineSource};

    fn packets(n: usize) -> Vec<Vec<u8>> {
        let mut enc = Encoder::new(Codec::Voip).unwrap();
        let mut src = SineSource::new(400.0, 0.4);
        (0..n)
            .map(|_| {
                let mut f = vec![0; FRAME_SAMPLES];
                src.read(&mut f);
                enc.encode(&f).unwrap()
            })
            .collect()
    }

    #[test]
    fn drops_late_conceals_gaps_and_resets_on_empty() {
        let p = packets(8);
        let id = Uuid::from_u128(1);
        let mut bank = SpeakerBank::default();
        assert_eq!(
            bank.on_sound(id, 0, &p[0]).unwrap().pcm.len(),
            FRAME_SAMPLES
        );
        assert!(bank.on_sound(id, 0, &p[0]).is_none(), "duplicate");
        // Packets 1 and 2 lost: two concealed frames plus the real one.
        assert_eq!(
            bank.on_sound(id, 3, &p[3]).unwrap().pcm.len(),
            3 * FRAME_SAMPLES
        );
        assert!(bank.on_sound(id, 2, &p[2]).is_none(), "late");
        // A long gap is not filled.
        assert_eq!(
            bank.on_sound(id, 50, &p[4]).unwrap().pcm.len(),
            FRAME_SAMPLES
        );
        let end = bank.on_sound(id, 51, &[]).unwrap();
        assert!(end.ended && end.pcm.is_empty());
        // A new talkspurt may restart numbering.
        assert!(bank.on_sound(id, 0, &p[5]).is_some());
    }
}
