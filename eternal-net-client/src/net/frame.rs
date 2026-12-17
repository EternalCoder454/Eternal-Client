//! The frame layer under every packet: a length prefix, and compression once
//! the server turns it on. Vanilla `Varint21FrameDecoder`,
//! `Varint21LengthFieldPrepender`, `CompressionDecoder` and
//! `CompressionEncoder`; encryption wraps the result in `conn`.

use std::io;

use flate2::{Compress, Compression, FlushCompress};
use pomme_protocol::wire::{read_varint, write_varint};
use thiserror::Error;

/// `Varint21FrameDecoder.MAX_VARINT21_BYTES`: the length prefix's width, so a
/// frame holds under 2 MiB. What the client sends stays within this.
const MAX_LENGTH_BYTES: usize = 3;
/// `CompressionDecoder.MAXIMUM_UNCOMPRESSED_LENGTH`; what the client sends
/// stays within this.
pub const MAX_UNCOMPRESSED_LENGTH: usize = 0x80_0000;
// Eternal: what the client accepts is more generous than vanilla's limits,
// which kick players on modded and large servers ("Packet Fixer"). Still
// bounded, so a hostile length can't make the client allocate without limit.
/// Eternal: the received length prefix may be four bytes (28 bits).
const RECV_LENGTH_BYTES: usize = 4;
/// Eternal: the largest frame accepted, 32 MiB.
pub const MAX_RECV_FRAME: usize = 32 << 20;
/// Eternal: the largest inflated packet accepted, 64 MiB.
pub const MAX_RECV_UNCOMPRESSED: usize = 64 << 20;

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("length wider than 21-bit")]
    LengthTooWide,
    #[error("Frame length cannot be zero")]
    ZeroLength,
    #[error("Badly compressed packet: {0}")]
    Compression(String),
    #[error("Packet too big (is {0}, should be less than {MAX_UNCOMPRESSED_LENGTH})")]
    TooBig(usize),
    #[error("Frame too big (is {0}, should be less than {MAX_RECV_FRAME})")]
    FrameTooBig(usize),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("Connection closed")]
    Closed,
}

/// `Varint21FrameDecoder.decode`: the whole frame at the start of `bytes` and
/// how many bytes it took with its prefix; `None` until all of it is there.
pub fn split(bytes: &[u8]) -> Result<Option<(&[u8], usize)>, FrameError> {
    let prefix = &bytes[..bytes.len().min(RECV_LENGTH_BYTES)];
    let Some(prefix_len) = prefix.iter().position(|byte| byte & 0x80 == 0) else {
        return if prefix.len() == RECV_LENGTH_BYTES {
            Err(FrameError::LengthTooWide)
        } else {
            Ok(None)
        };
    };
    let start = prefix_len + 1;
    let length = read_varint(prefix, &mut 0).expect("a terminated varint") as usize;
    if length == 0 {
        return Err(FrameError::ZeroLength);
    }
    if length > MAX_RECV_FRAME {
        return Err(FrameError::FrameTooBig(length));
    }
    Ok(bytes
        .get(start..start + length)
        .map(|frame| (frame, start + length)))
}

thread_local! {
    /// Eternal: see [`unpack`].
    static INFLATER: std::cell::RefCell<flate2::Decompress> =
        std::cell::RefCell::new(flate2::Decompress::new(true));
    /// Eternal: reusable zlib compressor (level 4 — ~2x faster than default
    /// level 6 with near-identical ratio) and scratch buffer for [`pack_into`],
    /// avoiding a 32 KiB+ encoder state allocation per compressed outbound packet.
    static DEFLATER: std::cell::RefCell<Compress> =
        std::cell::RefCell::new(Compress::new(Compression::new(4), true));
    static DEFLATE_SCRATCH: std::cell::RefCell<Vec<u8>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// `CompressionDecoder.decode`: a frame's packet, inflated when the server
/// compressed it. `compressed` is whether a threshold is set.
// Vanilla's client leaves the declared size unchecked
// (`validateDecompressed` is false); the cap keeps a hostile one from
// allocating gigabytes, and no server sends more, since its encoder refuses.
pub fn unpack(frame: &[u8], compressed: bool) -> Result<Box<[u8]>, FrameError> {
    if !compressed {
        return Ok(frame.into());
    }
    let mut pos = 0;
    let declared = read_varint(frame, &mut pos)
        .ok_or_else(|| FrameError::Compression("no uncompressed length".into()))?
        as usize;
    let body = &frame[pos..];
    if declared == 0 {
        return Ok(body.into());
    }
    if declared > MAX_RECV_UNCOMPRESSED {
        return Err(FrameError::Compression(format!(
            "size of {declared} is larger than protocol maximum of {MAX_RECV_UNCOMPRESSED}"
        )));
    }
    let mut packet = Vec::with_capacity(declared);
    // Vanilla inflates into a buffer of the declared size, so a longer
    // payload is cut off there and only a shorter one is an error.
    // Eternal: through one inflater per thread, reset for each packet,
    // rather than a new one (its state and 32 KiB window) every time.
    INFLATER
        .with_borrow_mut(|inflater| {
            inflater.reset(true);
            inflater.decompress_vec(body, &mut packet, flate2::FlushDecompress::Finish)
        })
        .map_err(|e| FrameError::Compression(e.to_string()))?;
    if packet.len() != declared {
        return Err(FrameError::Compression(format!(
            "actual length of uncompressed payload {} does not match declared size {declared}",
            packet.len()
        )));
    }
    Ok(packet.into())
}

/// `CompressionEncoder.encode` then `Varint21LengthFieldPrepender.encode`:
/// appends `packet` in wire framing directly to `out`, before encryption.
/// With a `threshold`, a packet at least that long is deflated via a
/// thread-local reusable compressor so outbound bursts avoid per-packet
/// encoder and buffer allocations.
pub fn pack_into(
    packet: &[u8],
    threshold: Option<u32>,
    out: &mut Vec<u8>,
) -> Result<(), FrameError> {
    if packet.len() > MAX_UNCOMPRESSED_LENGTH {
        return Err(FrameError::TooBig(packet.len()));
    }
    match threshold {
        None => {
            let body_len = packet.len();
            let prefix_len = varint_len(body_len as u32);
            if prefix_len > MAX_LENGTH_BYTES {
                return Err(FrameError::TooBig(body_len));
            }
            out.reserve(prefix_len + body_len);
            write_varint(out, body_len as u32);
            out.extend_from_slice(packet);
        }
        Some(threshold) if packet.len() < threshold as usize => {
            // 1 byte for data_length = 0, followed by raw packet bytes.
            let body_len = 1 + packet.len();
            let prefix_len = varint_len(body_len as u32);
            if prefix_len > MAX_LENGTH_BYTES {
                return Err(FrameError::TooBig(body_len));
            }
            out.reserve(prefix_len + body_len);
            write_varint(out, body_len as u32);
            out.push(0);
            out.extend_from_slice(packet);
        }
        Some(_) => {
            let uncomp_len = packet.len() as u32;
            DEFLATER.with_borrow_mut(|deflater| {
                DEFLATE_SCRATCH.with_borrow_mut(|scratch| {
                    deflater.reset();
                    scratch.clear();
                    write_varint(scratch, uncomp_len);
                    let bound = (packet.len() + (packet.len() >> 12) + 64).max(128);
                    if scratch.capacity() < bound {
                        scratch.reserve(bound - scratch.len());
                    }
                    loop {
                        // Eternal: resume after the input already taken when
                        // the first pass ran out of room.
                        let done = deflater.total_in() as usize;
                        let status = deflater
                            .compress_vec(&packet[done..], scratch, FlushCompress::Finish)
                            .map_err(|e| FrameError::Compression(e.to_string()))?;
                        match status {
                            flate2::Status::StreamEnd => break,
                            flate2::Status::Ok | flate2::Status::BufError => {
                                scratch.reserve(scratch.capacity().max(4096));
                            }
                        }
                    }
                    let body_len = scratch.len();
                    let prefix_len = varint_len(body_len as u32);
                    if prefix_len > MAX_LENGTH_BYTES {
                        return Err(FrameError::TooBig(body_len));
                    }
                    out.reserve(prefix_len + body_len);
                    write_varint(out, body_len as u32);
                    out.extend_from_slice(scratch);
                    if scratch.capacity() > 256 * 1024 {
                        scratch.shrink_to(64 * 1024);
                    }
                    Ok(())
                })
            })?;
        }
    }
    Ok(())
}

/// `CompressionEncoder.encode` then `Varint21LengthFieldPrepender.encode`:
/// `packet` as it goes on the wire, before encryption. With a `threshold`, a
/// packet at least that long is deflated.
pub fn pack(packet: &[u8], threshold: Option<u32>) -> Result<Vec<u8>, FrameError> {
    let mut frame = Vec::with_capacity(packet.len() + MAX_LENGTH_BYTES + 1);
    pack_into(packet, threshold, &mut frame)?;
    Ok(frame)
}

#[inline]
const fn varint_len(mut v: u32) -> usize {
    let mut n = 1;
    while v >= 0x80 {
        v >>= 7;
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use flate2::bufread::ZlibEncoder;

    use super::*;

    #[test]
    fn a_frame_is_split_once_it_has_fully_arrived() {
        assert!(matches!(split(&[]), Ok(None)));
        // A two-byte length still missing its second byte.
        assert!(matches!(split(&[0x80]), Ok(None)));
        assert!(matches!(split(&[2, 7]), Ok(None)));
        assert_eq!(split(&[2, 7, 8, 9]).unwrap(), Some((&[7, 8][..], 3)));

        let long = [vec![0x80, 0x01], vec![5; 128], vec![1]].concat();
        let (frame, taken) = split(&long).unwrap().unwrap();
        assert_eq!((frame.len(), taken), (128, 130));
    }

    #[test]
    fn a_bad_length_is_an_error() {
        assert!(matches!(split(&[0, 1]), Err(FrameError::ZeroLength)));
        assert!(matches!(
            split(&[0x80, 0x80, 0x80, 0x80, 0x01]),
            Err(FrameError::LengthTooWide)
        ));
        // Eternal: four bytes is the widest length accepted; it is still
        // capped at MAX_RECV_FRAME.
        assert!(matches!(split(&[0xff, 0xff, 0x7f]), Ok(None)));
        assert!(matches!(
            split(&[0xff, 0xff, 0xff, 0x7f]),
            Err(FrameError::FrameTooBig(_))
        ));
    }

    #[test]
    fn eternal_larger_than_vanilla_packets_are_accepted_and_absurd_ones_refused() {
        // A 10 MiB packet inflates; vanilla stops at 8 MiB.
        let big = vec![3u8; 10 << 20];
        let mut frame = Vec::new();
        write_varint(&mut frame, big.len() as u32);
        ZlibEncoder::new(&big[..], Compression::fast())
            .read_to_end(&mut frame)
            .unwrap();
        assert_eq!(unpack(&frame, true).unwrap().len(), big.len());
        // A frame between 2 MiB and the cap splits once it all arrived.
        let mut wire = Vec::new();
        write_varint(&mut wire, 3 << 20);
        wire.resize(wire.len() + (3 << 20), 1);
        assert_eq!(split(&wire).unwrap().unwrap().0.len(), 3 << 20);
        // An absurd declared size errors before anything is allocated.
        let mut huge = Vec::new();
        write_varint(&mut huge, (MAX_RECV_UNCOMPRESSED + 1) as u32);
        huge.extend([0x78, 0x9c]);
        assert!(matches!(
            unpack(&huge, true),
            Err(FrameError::Compression(_))
        ));
    }

    /// Eternal: random bytes don't shrink, so a 1 MiB packet outgrows the
    /// first output buffer and the compressor must resume mid-input.
    #[test]
    fn a_large_incompressible_packet_survives_the_reused_compressor() {
        let mut x = 0x2545_f491_u32;
        let packet: Vec<u8> = (0..1 << 20)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        for _ in 0..2 {
            let wire = pack(&packet, Some(256)).unwrap();
            let mut n = 0;
            let len = read_varint(&wire, &mut n).unwrap();
            assert_eq!(len as usize, wire.len() - n);
            assert_eq!(&*unpack(&wire[n..], true).unwrap(), &packet[..]);
        }
    }

    #[test]
    fn packets_round_trip_at_every_compression_setting() {
        let small = vec![1, 2, 3];
        let large: Vec<u8> = (0..4096u32).map(|i| (i % 7) as u8).collect();
        for threshold in [None, Some(256), Some(1)] {
            for packet in [&small, &large] {
                let wire = pack(packet, threshold).unwrap();
                let (frame, taken) = split(&wire).unwrap().unwrap();
                assert_eq!(taken, wire.len());
                assert_eq!(
                    *unpack(frame, threshold.is_some()).unwrap(),
                    packet[..],
                    "threshold {threshold:?}"
                );
            }
        }
    }

    #[test]
    fn the_layout_is_length_then_size_then_body() {
        assert_eq!(pack(&[7, 8], None).unwrap(), [2, 7, 8]);
        // Under the threshold: a zero size, then the packet as it is.
        assert_eq!(pack(&[7, 8], Some(256)).unwrap(), [3, 0, 7, 8]);
        // At the threshold: the size, then a zlib stream.
        let wire = pack(&[7; 64], Some(64)).unwrap();
        assert_eq!((wire[1], wire[2]), (64, 0x78));
        assert!(wire.len() < 64);
    }

    #[test]
    fn a_payload_shorter_than_declared_is_an_error_and_a_longer_one_is_cut() {
        let wire = pack(&[7; 64], Some(1)).unwrap();
        let (frame, _) = split(&wire).unwrap().unwrap();
        let with_size = |declared| {
            let mut frame = frame.to_vec();
            frame[0] = declared;
            unpack(&frame, true)
        };
        assert!(matches!(with_size(65), Err(FrameError::Compression(_))));
        assert_eq!(*with_size(63).unwrap(), [7; 63]);
        // Not a zlib stream at all.
        assert!(matches!(
            unpack(&[4, 1, 2, 3, 4], true),
            Err(FrameError::Compression(_))
        ));
        // A declared size past the protocol's maximum.
        let mut huge = Vec::new();
        write_varint(&mut huge, MAX_UNCOMPRESSED_LENGTH as u32 + 1);
        assert!(matches!(
            unpack(&huge, true),
            Err(FrameError::Compression(_))
        ));
    }

    /// Eternal: inflating a join's worth of chunk-sized packets, timed
    /// (`cargo test --release -p pomme-client --lib frame::tests::inflate_speed
    /// -- --ignored --nocapture`).
    #[test]
    #[ignore = "a timing, not a check"]
    fn inflate_speed() {
        // A column's worth of packed palette indices and light: runs of a
        // few values with some noise, as terrain is.
        let mut seed = 0x2545_f491_u32;
        let packet: Vec<u8> = (0..48 * 1024)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                if seed % 5 == 0 {
                    seed as u8
                } else {
                    (i / 97 % 6) as u8
                }
            })
            .collect();
        let wire = pack(&packet, Some(256)).unwrap();
        let (frame, _) = split(&wire).unwrap().unwrap();
        let started = std::time::Instant::now();
        let runs = 4000;
        for _ in 0..runs {
            assert_eq!(unpack(frame, true).unwrap().len(), packet.len());
        }
        let elapsed = started.elapsed();
        println!(
            "INFLATE {runs} x {} KiB ({} KiB on the wire): {:?}, {:.1} us each",
            packet.len() / 1024,
            frame.len() / 1024,
            elapsed,
            elapsed.as_secs_f64() * 1e6 / f64::from(runs),
        );
    }

    #[test]
    fn a_packet_past_the_maximum_isnt_written() {
        let packet = vec![0; MAX_UNCOMPRESSED_LENGTH + 1];
        assert!(matches!(pack(&packet, None), Err(FrameError::TooBig(_))));
        // Incompressible and too long for a 21-bit length.
        let noise: Vec<u8> = (0..3_000_000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        assert!(matches!(pack(&noise, None), Err(FrameError::TooBig(_))));
    }
}
