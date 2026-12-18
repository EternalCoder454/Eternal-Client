//! Where microphone samples come from, so tests and the harness can feed a
//! sine wave instead of opening a real device.

use crate::SAMPLE_RATE;

/// A mono 48 kHz capture source. `read` fills as much of `out` as is ready
/// and returns the sample count.
pub trait AudioSource: Send {
    fn read(&mut self, out: &mut [i16]) -> usize;

    /// Eternal: false once the device behind it is gone (unplugged).
    fn connected(&self) -> bool {
        true
    }
}

/// A steady tone.
pub struct SineSource {
    phase: f64,
    step: f64,
    amplitude: f64,
}

impl SineSource {
    pub fn new(hz: f64, amplitude: f64) -> Self {
        Self {
            phase: 0.0,
            step: std::f64::consts::TAU * hz / f64::from(SAMPLE_RATE),
            amplitude: amplitude.clamp(0.0, 1.0),
        }
    }
}

impl AudioSource for SineSource {
    fn read(&mut self, out: &mut [i16]) -> usize {
        for s in out.iter_mut() {
            *s = (self.phase.sin() * self.amplitude * f64::from(i16::MAX)) as i16;
            self.phase = (self.phase + self.step) % std::f64::consts::TAU;
        }
        out.len()
    }
}

/// Digital silence.
pub struct SilenceSource;

impl AudioSource for SilenceSource {
    fn read(&mut self, out: &mut [i16]) -> usize {
        out.fill(0);
        out.len()
    }
}
