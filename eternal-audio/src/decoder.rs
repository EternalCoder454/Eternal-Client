use std::io::{self, Read};
use std::sync::Mutex;

use eternal_resources::{ReadStream, ResourceContent};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions, ReadOnlySource};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

// Symphonia requires Sync even though reads use exclusive access.
struct AudioReader(Mutex<ReadStream>);

impl Read for AudioReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0
            .get_mut()
            .map_err(|_| io::Error::other("audio reader mutex poisoned"))?
            .read(buf)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcmFormat {
    pub channels: u16,
    pub sample_rate: u32,
}

#[derive(Debug)]
pub struct DecodedSound {
    pub format: PcmFormat,
    pub samples: Vec<i16>,
}

pub struct StreamDecoder {
    label: String,
    format_reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    format: PcmFormat,
    pending: Vec<i16>,
    pending_offset: usize,
}

impl StreamDecoder {
    pub fn open(content: &ResourceContent) -> Result<Self, String> {
        guarded(&content.id().to_string(), || Self::open_unguarded(content))
    }

    fn open_unguarded(content: &ResourceContent) -> Result<Self, String> {
        let label = format!("{} from {:?}", content.id(), content.origin());
        let reader = content
            .open()
            .map_err(|e| format!("failed to open {label}: {e}"))?;
        let source = ReadOnlySource::new(AudioReader(Mutex::new(reader)));
        let stream = MediaSourceStream::new(Box::new(source), MediaSourceStreamOptions::default());
        let mut hint = Hint::new();
        hint.with_extension("ogg");
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|e| format!("failed to probe {label}: {e}"))?;
        let format_reader = probed.format;
        let track = format_reader
            .default_track()
            .ok_or_else(|| format!("{label} has no default audio track"))?;
        if track.codec_params.codec == CODEC_TYPE_NULL {
            return Err(format!("{label} has no decodable codec"));
        }
        let channels = track
            .codec_params
            .channels
            .ok_or_else(|| format!("{label} has no channel metadata"))?
            .count();
        let channels =
            u16::try_from(channels).map_err(|_| format!("{label} has too many channels"))?;
        if !matches!(channels, 1 | 2) {
            return Err(format!("{label} uses unsupported {channels}-channel audio"));
        }
        let sample_rate = track
            .codec_params
            .sample_rate
            .ok_or_else(|| format!("{label} has no sample-rate metadata"))?;
        // Eternal: a crafted rate (up to 2^32) sized a one-second read
        // buffer of gigabytes, and the failed allocation ended the game.
        if !(1_000..=384_000).contains(&sample_rate) {
            return Err(format!(
                "{label} has an unsupported sample rate ({sample_rate} Hz)"
            ));
        }
        let track_id = track.id;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| format!("failed to create decoder for {label}: {e}"))?;

        Ok(Self {
            label,
            format_reader,
            decoder,
            track_id,
            format: PcmFormat {
                channels,
                sample_rate,
            },
            pending: Vec::new(),
            pending_offset: 0,
        })
    }

    pub fn format(&self) -> PcmFormat {
        self.format
    }

    pub fn read_samples(&mut self, max_samples: usize) -> Result<Vec<i16>, String> {
        let label = self.label.clone();
        guarded(&label, || self.read_samples_unguarded(max_samples))
    }

    fn read_samples_unguarded(&mut self, max_samples: usize) -> Result<Vec<i16>, String> {
        let mut output = Vec::with_capacity(max_samples);
        self.drain_pending(&mut output, max_samples);

        while output.len() < max_samples {
            let packet = match self.format_reader.next_packet() {
                Ok(packet) => packet,
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(SymphoniaError::IoError(e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    break;
                }
                Err(e) => {
                    return Err(format!("failed to read {}: {e}", self.label));
                }
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(SymphoniaError::IoError(e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    break;
                }
                Err(e) => {
                    return Err(format!("failed to decode {}: {e}", self.label));
                }
            };

            let spec = *decoded.spec();
            if spec.channels.count() != usize::from(self.format.channels)
                || spec.rate != self.format.sample_rate
            {
                return Err(format!("{} changed PCM format mid-stream", self.label));
            }
            let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            samples.copy_interleaved_ref(decoded);
            self.pending.clear();
            self.pending
                .extend(samples.samples().iter().copied().map(vanilla_pcm_i16));
            self.pending_offset = 0;
            self.drain_pending(&mut output, max_samples);
        }

        Ok(output)
    }

    fn drain_pending(&mut self, output: &mut Vec<i16>, max_samples: usize) {
        let wanted = max_samples.saturating_sub(output.len());
        let available = self.pending.len().saturating_sub(self.pending_offset);
        let take = wanted.min(available);
        output.extend_from_slice(&self.pending[self.pending_offset..self.pending_offset + take]);
        self.pending_offset += take;
        if self.pending_offset == self.pending.len() {
            self.pending.clear();
            self.pending_offset = 0;
        }
    }
}

/// Eternal: the longest sound decoded whole (vanilla's longest unstreamed
/// sounds are a few seconds; music and discs stream).
pub const MAX_STATIC_SECONDS: usize = 120;

/// Eternal: [`decode_all`]'s error for a sound past [`MAX_STATIC_SECONDS`].
pub const TOO_LONG: &str = "too long to decode whole";

/// Eternal: a panic decoding one file (a malformed `.ogg` from a server
/// pack) is that file's error; it ended the sound thread, and every sound
/// with it, for the rest of the session.
pub(crate) fn guarded<T>(label: &str, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err(format!("decoding {label} panicked")))
}

pub fn decode_all(content: &ResourceContent) -> Result<DecodedSound, String> {
    guarded(&content.id().to_string(), || decode_all_unguarded(content))
}

fn decode_all_unguarded(content: &ResourceContent) -> Result<DecodedSound, String> {
    let mut decoder = StreamDecoder::open(content)?;
    let format = decoder.format();
    let chunk_samples = usize::try_from(format.sample_rate)
        .unwrap_or(usize::MAX)
        .saturating_mul(usize::from(format.channels));
    // Eternal: a sound decoded whole is at most this long; a server pack's
    // hour-long track not marked `stream` took over a gigabyte and stalled
    // every other sound while it decoded. Longer ones are streamed.
    let limit = chunk_samples.saturating_mul(MAX_STATIC_SECONDS);
    let mut samples = Vec::new();
    loop {
        let chunk = decoder.read_samples(chunk_samples)?;
        if chunk.is_empty() {
            break;
        }
        samples.extend(chunk);
        if samples.len() >= limit {
            return Err(TOO_LONG.to_owned());
        }
    }
    Ok(DecodedSound { format, samples })
}

pub fn vanilla_pcm_i16(sample: f32) -> i16 {
    let value = (sample * 32767.5 - 0.5) as i32;
    value.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_conversion_matches_vanilla_boundaries() {
        assert_eq!(vanilla_pcm_i16(-2.0), i16::MIN);
        assert_eq!(vanilla_pcm_i16(-1.0), i16::MIN);
        assert_eq!(vanilla_pcm_i16(0.0), 0);
        assert_eq!(vanilla_pcm_i16(1.0), i16::MAX);
        assert_eq!(vanilla_pcm_i16(2.0), i16::MAX);
    }
}
