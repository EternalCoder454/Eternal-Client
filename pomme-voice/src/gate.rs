//! Deciding when to transmit (push-to-talk or voice activation) and turning
//! captured frames into Mic packets.

use crate::opus::{Codec, Encoder, OpusError};
use crate::proto::Packet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    PushToTalk,
    Voice,
}

/// A frame's RMS level in dBFS (`-100` for silence).
pub fn level_db(frame: &[i16]) -> f32 {
    if frame.is_empty() {
        return -100.0;
    }
    let mean = frame.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / frame.len() as f64;
    let rms = mean.sqrt() / f64::from(i16::MAX);
    if rms <= 1e-5 {
        -100.0
    } else {
        (20.0 * rms.log10()) as f32
    }
}

/// Voice activation keeps transmitting this many frames after the level
/// drops, so word endings and short pauses are not clipped.
pub const HANGOVER_FRAMES: u32 = 15;

#[derive(Clone, Debug)]
pub struct Gate {
    pub mode: Activation,
    pub threshold_db: f32,
    hang: u32,
}

impl Gate {
    pub fn new(mode: Activation, threshold_db: f32) -> Self {
        Self {
            mode,
            threshold_db,
            hang: 0,
        }
    }

    /// Whether this frame should be sent. A muted microphone never is.
    pub fn open(&mut self, frame: &[i16], ptt_held: bool, muted: bool) -> bool {
        if muted {
            self.hang = 0;
            return false;
        }
        match self.mode {
            Activation::PushToTalk => ptt_held,
            Activation::Voice => {
                if level_db(frame) >= self.threshold_db {
                    self.hang = HANGOVER_FRAMES;
                    true
                } else if self.hang > 0 {
                    self.hang -= 1;
                    true
                } else {
                    false
                }
            }
        }
    }
}

/// Capture frames in, Mic packets out: gating, Opus, sequence numbers, and
/// the empty packet SVC servers and clients read as "stopped talking".
pub struct Transmitter {
    pub gate: Gate,
    encoder: Encoder,
    seq: i64,
    talking: bool,
}

impl Transmitter {
    pub fn new(codec: Codec, gate: Gate) -> Result<Self, OpusError> {
        Ok(Self {
            gate,
            encoder: Encoder::new(codec)?,
            seq: 0,
            talking: false,
        })
    }

    pub fn talking(&self) -> bool {
        self.talking
    }

    pub fn step(
        &mut self,
        frame: &[i16],
        ptt_held: bool,
        muted: bool,
        whisper: bool,
    ) -> Option<Packet> {
        if self.gate.open(frame, ptt_held, muted) {
            self.talking = true;
            let data = self.encoder.encode(frame).ok()?;
            let seq = self.seq;
            self.seq += 1;
            Some(Packet::Mic { data, seq, whisper })
        } else if self.talking {
            self.talking = false;
            let seq = self.seq;
            self.seq += 1;
            Some(Packet::Mic {
                data: Vec::new(),
                seq,
                whisper,
            })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FRAME_SAMPLES;
    use crate::source::{AudioSource, SilenceSource, SineSource};

    fn loud() -> Vec<i16> {
        let mut f = vec![0; FRAME_SAMPLES];
        SineSource::new(300.0, 0.5).read(&mut f);
        f
    }

    fn quiet() -> Vec<i16> {
        let mut f = vec![0; FRAME_SAMPLES];
        SilenceSource.read(&mut f);
        f
    }

    #[test]
    fn levels() {
        assert_eq!(level_db(&quiet()), -100.0);
        let db = level_db(&loud());
        assert!((-10.0..-8.0).contains(&db), "{db}");
    }

    #[test]
    fn push_to_talk_follows_the_key_and_mute_wins() {
        let mut g = Gate::new(Activation::PushToTalk, -50.0);
        assert!(!g.open(&loud(), false, false));
        assert!(g.open(&quiet(), true, false));
        assert!(!g.open(&loud(), true, true));
    }

    #[test]
    fn voice_activation_uses_threshold_and_hangover() {
        let mut g = Gate::new(Activation::Voice, -30.0);
        assert!(!g.open(&quiet(), true, false));
        assert!(g.open(&loud(), false, false));
        for _ in 0..HANGOVER_FRAMES {
            assert!(g.open(&quiet(), false, false));
        }
        assert!(!g.open(&quiet(), false, false));
        // A level under the threshold does not open it.
        let mut g = Gate::new(Activation::Voice, 0.0);
        assert!(!g.open(&loud(), false, false));
        // Muting cancels a pending hangover.
        let mut g = Gate::new(Activation::Voice, -30.0);
        g.open(&loud(), false, false);
        assert!(!g.open(&quiet(), false, true));
        assert!(!g.open(&quiet(), false, false));
    }

    #[test]
    fn transmitter_numbers_packets_and_ends_with_an_empty_one() {
        let mut t =
            Transmitter::new(Codec::Voip, Gate::new(Activation::PushToTalk, -50.0)).unwrap();
        assert!(t.step(&loud(), false, false, false).is_none());
        let a = t.step(&loud(), true, false, true).unwrap();
        let b = t.step(&loud(), true, false, true).unwrap();
        let end = t.step(&loud(), false, false, true).unwrap();
        assert!(t.step(&loud(), false, false, true).is_none());
        match (a, b, end) {
            (
                Packet::Mic {
                    data,
                    seq: 0,
                    whisper: true,
                },
                Packet::Mic { seq: 1, .. },
                Packet::Mic {
                    data: tail, seq: 2, ..
                },
            ) => {
                assert!(!data.is_empty());
                assert!(tail.is_empty());
            }
            other => panic!("{other:?}"),
        }
    }
}
