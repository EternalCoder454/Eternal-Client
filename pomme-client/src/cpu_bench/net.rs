//! Eternal: the net stack's per-packet costs: the frame split, inflating a
//! chunk packet (with the candidate inflaters), deflating a small outbound
//! packet and the AES/CFB8 stream both ways.

use std::hint::black_box;

use aes::Aes128;
use aes::cipher::inout::InOutBuf;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use criterion::{Criterion, Throughput};
use eternal_net_client::net::{crypt, frame};
use eternal_world::block::BlockStateTable;
use pomme_protocol::wire::write_varint;

use super::chunk_decode::scene_frame;
use super::fixtures::Scene;

pub fn bench(c: &mut Criterion, block_state_table: BlockStateTable) {
    bench_split(c);
    bench_inflate(c, block_state_table);
    bench_deflate(c);
    bench_cipher(c);
}

/// A burst of small packets, as movement, entity and chat traffic is, with a
/// few larger ones.
fn burst() -> (Vec<u8>, usize) {
    let mut seed = 7u32;
    let mut wire = Vec::new();
    let mut count = 0;
    while wire.len() < 256 * 1024 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let len = match seed % 16 {
            0 => 2000 + (seed >> 8) as usize % 30_000,
            1..=4 => 100 + (seed >> 8) as usize % 400,
            _ => 5 + (seed >> 8) as usize % 40,
        };
        write_varint(&mut wire, len as u32);
        wire.extend((0..len).map(|i| (i as u32 ^ seed) as u8));
        count += 1;
    }
    (wire, count)
}

fn bench_split(c: &mut Criterion) {
    let (wire, count) = burst();
    let mut group = c.benchmark_group("net_frame");
    group.throughput(Throughput::Elements(count as u64));
    group.bench_function("split", |b| {
        b.iter(|| {
            let mut rest = black_box(&wire[..]);
            let mut frames = 0;
            while let Some((_, taken)) = frame::split(rest).expect("whole frames") {
                rest = &rest[taken..];
                frames += 1;
            }
            black_box(frames)
        });
    });
    group.finish();
}

/// What a candidate inflater makes of a zlib stream and its declared size.
type Inflate = fn(&[u8], usize) -> Option<Vec<u8>>;

pub(crate) fn zune(body: &[u8], declared: usize) -> Option<Vec<u8>> {
    use zune_inflate::{DeflateDecoder, DeflateOptions};
    let options = DeflateOptions::default()
        .set_limit(declared)
        .set_size_hint(declared)
        .set_confirm_checksum(true);
    DeflateDecoder::new_with_options(body, options)
        .decode_zlib()
        .ok()
}

fn fdeflate(body: &[u8], declared: usize) -> Option<Vec<u8>> {
    fdeflate::decompress_to_vec_bounded(body, declared + 1).ok()
}

fn flate2_reference(body: &[u8], declared: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(declared);
    let mut d = flate2::Decompress::new(true);
    d.decompress_vec(body, &mut out, flate2::FlushDecompress::Finish)
        .ok()?;
    Some(out)
}

fn bench_inflate(c: &mut Criterion, block_state_table: BlockStateTable) {
    let backends: [(&str, Inflate); 3] = [
        ("zune", zune),
        ("fdeflate", fdeflate),
        ("flate2", flate2_reference),
    ];
    let mut group = c.benchmark_group("net_inflate");
    for scene in Scene::ALL {
        let packet = scene_frame(scene, block_state_table);
        let wire = frame::pack(&packet, Some(256)).expect("packs");
        let (framed, _) = frame::split(&wire).unwrap().unwrap();
        let mut at = 0;
        let declared = pomme_protocol::wire::read_varint(framed, &mut at).unwrap() as usize;
        let body = &framed[at..];
        assert_eq!(declared, packet.len());
        eprintln!(
            "net_inflate/{}: {} bytes -> {} on the wire",
            scene.name(),
            packet.len(),
            body.len()
        );
        group.throughput(Throughput::Bytes(packet.len() as u64));
        group.bench_function(format!("unpack/{}", scene.name()), |b| {
            b.iter(|| black_box(frame::unpack(black_box(framed), true).unwrap()));
        });
        for (name, inflate) in backends {
            if inflate(body, declared).as_deref() != Some(&packet[..]) {
                eprintln!("net_inflate: {name} does not round-trip {}", scene.name());
                continue;
            }
            group.bench_function(format!("{name}/{}", scene.name()), |b| {
                b.iter(|| black_box(inflate(black_box(body), declared)));
            });
        }
    }
    group.finish();
}

fn bench_deflate(c: &mut Criterion) {
    // A chat message or a command, the largest thing a client usually sends.
    let small: Vec<u8> = (0..300u32).map(|i| 32 + (i * 7 % 90) as u8).collect();
    let mut group = c.benchmark_group("net_deflate");
    group.throughput(Throughput::Bytes(small.len() as u64));
    group.bench_function("pack_compressed_300b", |b| {
        b.iter(|| black_box(frame::pack(black_box(&small), Some(256)).unwrap()));
    });
    group.bench_function("pack_stored_300b", |b| {
        b.iter(|| black_box(frame::pack(black_box(&small), Some(1024)).unwrap()));
    });
    group.finish();
}

fn bench_cipher(c: &mut Criterion) {
    let key = [0x42u8; 16];
    let plain: Vec<u8> = (0..64 * 1024u32).map(|i| ((i * 31) >> 2) as u8).collect();
    let mut group = c.benchmark_group("net_cfb8");
    group.throughput(Throughput::Bytes(plain.len() as u64));

    let mut encryptor = cfb8::Encryptor::<Aes128>::new(&key.into(), &key.into());
    let mut buf = plain.clone();
    group.bench_function("encrypt", |b| {
        b.iter(|| {
            let (blocks, _) = InOutBuf::from(&mut buf[..]).into_chunks();
            encryptor.encrypt_blocks_inout(blocks);
            black_box(&buf);
        });
    });

    let mut wire = plain.clone();
    let (mut e, _) = crypt::ciphers(&key);
    crypt::encrypt(&mut e, &mut wire);
    // The serial `cfb8` decryptor the client used to run.
    let mut reference = cfb8::Decryptor::<Aes128>::new(&key.into(), &key.into());
    let mut buf = wire.clone();
    group.bench_function("decrypt_cfb8_crate", |b| {
        b.iter(|| {
            let (blocks, _) = InOutBuf::from(&mut buf[..]).into_chunks();
            reference.decrypt_blocks_inout(blocks);
            black_box(&buf);
        });
    });
    let (_, mut batched) = crypt::ciphers(&key);
    let mut buf = wire.clone();
    group.bench_function("decrypt_batched", |b| {
        b.iter(|| {
            crypt::decrypt(&mut batched, &mut buf);
            black_box(&buf);
        });
    });
    group.finish();
}
