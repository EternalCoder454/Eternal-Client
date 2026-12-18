// SPDX-License-Identifier: GPL-3.0-or-later
//! Eternal: opens "protected" pack zips the way vanilla does.
//!
//! Some servers ship packs built to break unzip tools: the end record claims
//! a multi-disk archive (disk 65535) with zero entries, every local file
//! header is zeroed, and the directory's CRCs and uncompressed sizes are
//! bogus. Java's `ZipFile`, which vanilla uses, only trusts the central
//! directory's offsets, compressed sizes and methods, and inflates to the end
//! of each stream, so vanilla loads them; the `zip` crate refuses. When it
//! does, this rebuilds a clean copy beside the pack the way Java reads it,
//! and that copy is opened instead. The original (and its hash) is untouched.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};

const EOCD_SIG: &[u8; 4] = b"PK\x05\x06";
const CENTRAL_SIG: &[u8; 4] = b"PK\x01\x02";
const EOCD_LEN: usize = 22;
/// The record sits within the last 22 bytes plus a comment of at most 64 KiB.
const SEARCH: usize = EOCD_LEN + u16::MAX as usize;
/// No one pack entry inflates past this (zip-bomb guard).
const MAX_ENTRY: u64 = 512 * 1024 * 1024;

/// The clean copy's path, written (or reused) if `path` reads the way Java's
/// reader reads it; `None` when it doesn't.
pub(super) fn repaired_copy(path: &Path) -> io::Result<Option<PathBuf>> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".eternal-repaired.zip");
    let copy = path.with_file_name(name);
    // Eternal: the copy is reused only for the exact source it was made
    // from (size and modified time, in a stamp beside it): "copy newer than
    // the pack" kept a stale copy of an updated pack after the clock had
    // been wrong or moved back.
    let stamp_path = copy.with_extension("source");
    let stamp = fs::metadata(path).ok().map(|m| {
        let modified = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        format!("{} {modified}", m.len())
    });
    if copy.exists() && stamp.is_some() && fs::read_to_string(&stamp_path).ok() == stamp {
        return Ok(Some(copy));
    }
    let Some(bytes) = rebuild(&fs::read(path)?) else {
        return Ok(None);
    };
    let partial = copy.with_extension(format!("{}.partial", std::process::id()));
    fs::write(&partial, &bytes)?;
    fs::rename(&partial, &copy)?;
    if let Some(stamp) = stamp {
        let _ = fs::write(&stamp_path, stamp);
    }
    tracing::info!(path = %path.display(), "Rebuilt a protected pack zip the way vanilla reads it");
    Ok(Some(copy))
}

/// Java's view of `bytes` as a fresh, valid zip; `None` when there's no
/// readable central directory.
fn rebuild(bytes: &[u8]) -> Option<Vec<u8>> {
    let u16_at = |i: usize| -> Option<usize> {
        Some(u16::from_le_bytes(bytes.get(i..i + 2)?.try_into().ok()?) as usize)
    };
    let u32_at = |i: usize| -> Option<usize> {
        Some(u32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?) as usize)
    };
    let start = bytes.len().saturating_sub(SEARCH);
    let at = start + bytes[start..].windows(4).rposition(|w| w == EOCD_SIG)?;
    let size = u32_at(at + 12)?;
    let offset = u32_at(at + 16)?;
    let end = offset.checked_add(size).filter(|&end| end <= at)?;

    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(1))
        .large_file(false);
    let mut seen = HashSet::new();
    let mut entries = 0usize;
    let mut i = offset;
    while i < end {
        if bytes.get(i..i + 4)? != CENTRAL_SIG {
            return None;
        }
        let method = u16_at(i + 10)?;
        let compressed = u32_at(i + 20)?;
        let (name_len, extra, comment) = (u16_at(i + 28)?, u16_at(i + 30)?, u16_at(i + 32)?);
        let local = u32_at(i + 42)?;
        let name = String::from_utf8_lossy(bytes.get(i + 46..i + 46 + name_len)?).into_owned();
        i += 46 + name_len + extra + comment;
        entries += 1;
        if name.ends_with('/') || !seen.insert(name.clone()) {
            continue;
        }
        // Java skips the local header by its own name and extra lengths.
        let data = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let raw = bytes.get(data..data.checked_add(compressed)?)?;
        let mut content = Vec::new();
        match method {
            0 => content.extend_from_slice(raw),
            8 => {
                flate2::read::DeflateDecoder::new(raw)
                    .take(MAX_ENTRY)
                    .read_to_end(&mut content)
                    .ok()?;
            }
            _ => continue,
        }
        out.start_file(name, options).ok()?;
        out.write_all(&content).ok()?;
    }
    (entries > 0).then_some(())?;
    Some(out.finish().ok()?.into_inner())
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read, Write};

    use super::*;

    fn pack() -> Vec<u8> {
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        out.start_file("pack.mcmeta", options).unwrap();
        out.write_all(br#"{"pack":{"pack_format":1,"description":""}}"#)
            .unwrap();
        out.add_directory("assets/", options).unwrap();
        out.start_file("assets/minecraft/a.txt", options).unwrap();
        out.write_all(&b"hello ".repeat(100)).unwrap();
        let stored = options.compression_method(zip::CompressionMethod::Stored);
        out.start_file("assets/minecraft/b.txt", stored).unwrap();
        out.write_all(b"stored").unwrap();
        out.finish().unwrap().into_inner()
    }

    /// What a server's pack does: disk 65535 and no entries in the end
    /// record, zeroed local headers, bogus CRCs and uncompressed sizes.
    fn protect(bytes: &mut [u8]) {
        let at = bytes.windows(4).rposition(|w| w == EOCD_SIG).unwrap();
        bytes[at + 4..at + 6].copy_from_slice(&u16::MAX.to_le_bytes());
        bytes[at + 8..at + 12].fill(0);
        let offset = u32::from_le_bytes(bytes[at + 16..at + 20].try_into().unwrap()) as usize;
        let mut i = offset;
        while i < at {
            let field = |b: &[u8], k: usize| u16::from_le_bytes([b[i + k], b[i + k + 1]]) as usize;
            let (n, e, c) = (field(bytes, 28), field(bytes, 30), field(bytes, 32));
            let local = u32::from_le_bytes(bytes[i + 42..i + 46].try_into().unwrap()) as usize;
            let (ln, le) = (
                u16::from_le_bytes([bytes[local + 26], bytes[local + 27]]) as usize,
                u16::from_le_bytes([bytes[local + 28], bytes[local + 29]]) as usize,
            );
            bytes[i + 16..i + 20].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
            bytes[i + 24..i + 28].copy_from_slice(&0xFFFF_FF7Fu32.to_le_bytes());
            // Zero the local header but keep the data where it was, as the
            // pack does by padding its name and extra into the data's front.
            bytes[local + 4..local + 30].fill(0);
            bytes[local + 28..local + 30].copy_from_slice(&((ln + le) as u16).to_le_bytes());
            i += 46 + n + e + c;
        }
    }

    fn read(bytes: Vec<u8>, name: &str) -> String {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut text = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    }

    #[test]
    fn protected_pack_is_rebuilt_as_java_reads_it() {
        let mut bytes = pack();
        protect(&mut bytes);
        assert!(zip::ZipArchive::new(Cursor::new(bytes.clone())).is_err());
        let clean = rebuild(&bytes).unwrap();
        assert_eq!(
            read(clean.clone(), "assets/minecraft/a.txt"),
            "hello ".repeat(100)
        );
        assert_eq!(read(clean.clone(), "assets/minecraft/b.txt"), "stored");
        assert!(read(clean, "pack.mcmeta").contains("pack_format"));
    }

    #[test]
    fn non_zips_are_left_alone() {
        assert!(rebuild(b"not a zip").is_none());
        let mut broken = pack();
        let at = broken.windows(4).rposition(|w| w == EOCD_SIG).unwrap();
        broken[at + 16..at + 20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(rebuild(&broken).is_none());
    }
}
