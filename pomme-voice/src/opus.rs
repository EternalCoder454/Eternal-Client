//! Thin safe wrappers over libopus (`audiopus_sys` builds it from source with
//! CMake on Linux and Windows, so no system library is needed).

use std::os::raw::c_int;

use libopus_sys as ffi;

use crate::{FRAME_SAMPLES, SAMPLE_RATE};

/// SVC's `codec` byte from the secret packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Voip,
    Audio,
    RestrictedLowDelay,
}

impl Codec {
    pub fn from_byte(b: u8) -> Self {
        match b {
            1 => Self::Audio,
            2 => Self::RestrictedLowDelay,
            _ => Self::Voip,
        }
    }

    pub fn to_byte(self) -> u8 {
        match self {
            Self::Voip => 0,
            Self::Audio => 1,
            Self::RestrictedLowDelay => 2,
        }
    }

    fn application(self) -> c_int {
        match self {
            Self::Voip => ffi::OPUS_APPLICATION_VOIP as c_int,
            Self::Audio => ffi::OPUS_APPLICATION_AUDIO as c_int,
            Self::RestrictedLowDelay => ffi::OPUS_APPLICATION_RESTRICTED_LOWDELAY as c_int,
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("opus error {0}")]
pub struct OpusError(pub i32);

pub struct Encoder(*mut ffi::OpusEncoder);

// SAFETY: libopus encoder state has no thread affinity; it is only used
// through `&mut self`.
unsafe impl Send for Encoder {}

impl Encoder {
    pub fn new(codec: Codec) -> Result<Self, OpusError> {
        let mut err = 0;
        // SAFETY: valid rate/channel arguments and an out-pointer to `err`.
        let ptr = unsafe {
            ffi::opus_encoder_create(SAMPLE_RATE as i32, 1, codec.application(), &mut err)
        };
        if err != ffi::OPUS_OK as c_int || ptr.is_null() {
            return Err(OpusError(err));
        }
        // Speech at about 32 kbit/s keeps a datagram near 80 bytes.
        // SAFETY: `ptr` is a live encoder and the request takes one i32.
        unsafe {
            ffi::opus_encoder_ctl(ptr, ffi::OPUS_SET_BITRATE_REQUEST as c_int, 32_000i32);
        }
        Ok(Self(ptr))
    }

    /// Encodes one 960-sample frame.
    pub fn encode(&mut self, pcm: &[i16]) -> Result<Vec<u8>, OpusError> {
        assert_eq!(pcm.len(), FRAME_SAMPLES, "voice frames are 20 ms");
        let mut out = vec![0u8; 1275];
        // SAFETY: `pcm` holds FRAME_SAMPLES samples and `out` its stated
        // capacity; the encoder is live.
        let n = unsafe {
            ffi::opus_encode(
                self.0,
                pcm.as_ptr(),
                FRAME_SAMPLES as c_int,
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        if n < 0 {
            return Err(OpusError(n));
        }
        out.truncate(n as usize);
        Ok(out)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: created by opus_encoder_create and destroyed once.
        unsafe { ffi::opus_encoder_destroy(self.0) };
    }
}

pub struct Decoder(*mut ffi::OpusDecoder);

// SAFETY: as for `Encoder`.
unsafe impl Send for Decoder {}

impl Decoder {
    pub fn new() -> Result<Self, OpusError> {
        let mut err = 0;
        // SAFETY: valid rate/channel arguments and an out-pointer to `err`.
        let ptr = unsafe { ffi::opus_decoder_create(SAMPLE_RATE as i32, 1, &mut err) };
        if err != ffi::OPUS_OK as c_int || ptr.is_null() {
            return Err(OpusError(err));
        }
        Ok(Self(ptr))
    }

    /// Decodes one packet to up to a frame of samples; an empty `data` asks
    /// libopus for packet-loss concealment.
    pub fn decode(&mut self, data: &[u8]) -> Result<Vec<i16>, OpusError> {
        let mut out = vec![0i16; FRAME_SAMPLES];
        // SAFETY: `data` and `out` are valid for their stated lengths.
        let n = unsafe {
            ffi::opus_decode(
                self.0,
                if data.is_empty() {
                    std::ptr::null()
                } else {
                    data.as_ptr()
                },
                data.len() as i32,
                out.as_mut_ptr(),
                FRAME_SAMPLES as c_int,
                0,
            )
        };
        if n < 0 {
            return Err(OpusError(n));
        }
        out.truncate(n as usize);
        Ok(out)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: created by opus_decoder_create and destroyed once.
        unsafe { ffi::opus_decoder_destroy(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{AudioSource, SineSource};

    #[test]
    fn sine_survives_an_opus_round_trip() {
        let mut src = SineSource::new(440.0, 0.5);
        let mut enc = Encoder::new(Codec::Voip).unwrap();
        let mut dec = Decoder::new().unwrap();
        let mut last = Vec::new();
        for _ in 0..25 {
            let mut frame = vec![0i16; FRAME_SAMPLES];
            assert_eq!(src.read(&mut frame), FRAME_SAMPLES);
            let packet = enc.encode(&frame).unwrap();
            assert!(!packet.is_empty() && packet.len() < 400, "{}", packet.len());
            last = dec.decode(&packet).unwrap();
            assert_eq!(last.len(), FRAME_SAMPLES);
        }
        // The tail of the stream still carries a tone at about the input level.
        let rms =
            (last.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / last.len() as f64).sqrt();
        assert!(rms > 5_000.0 && rms < 16_000.0, "rms {rms}");
        // Concealment yields a full frame.
        assert_eq!(dec.decode(&[]).unwrap().len(), FRAME_SAMPLES);
    }
}
