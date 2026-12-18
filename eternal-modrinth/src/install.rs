// Eternal: downloads a pack file to a `.part` next to its destination,
// checks the hash Modrinth lists for it, and only then renames it into the
// pack folder, so a cut-off or tampered download never shows up as a pack.
// GPL-3.0-or-later.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use sha1::Digest as _;

use super::api::VersionFile;
use super::client::{self, Result};

/// The most a pack download may be.
pub const MAX_BYTES: u64 = 500 * 1024 * 1024;

/// How far a download has got, shared with the screen drawing it.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

impl Progress {
    /// Done as a fraction, 0 while the size is unknown.
    pub fn fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return 0.0;
        }
        (self.done.load(Ordering::Relaxed) as f32 / total as f32).clamp(0.0, 1.0)
    }
}

/// The digest a download must match: sha512 when Modrinth lists one, else
/// sha1. A file with neither is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expected {
    Sha512(String),
    Sha1(String),
}

impl Expected {
    pub fn of(file: &VersionFile) -> Result<Self> {
        let clean = |h: &Option<String>| {
            h.as_ref()
                .map(|h| h.trim().to_ascii_lowercase())
                .filter(|h| !h.is_empty())
        };
        if let Some(h) = clean(&file.hashes.sha512) {
            return Ok(Self::Sha512(h));
        }
        if let Some(h) = clean(&file.hashes.sha1) {
            return Ok(Self::Sha1(h));
        }
        Err("Modrinth lists no hash for this file, so it can't be checked".into())
    }
}

/// A file name that stays in the folder: no path, nothing hidden, `.zip`.
pub fn safe_file_name(name: &str) -> Result<String> {
    safe_file_name_with(name, ".zip")
}

/// Eternal: [`safe_file_name`] for a file ending in `extension` (`.jar`
/// for a server's mods and plugins).
pub fn safe_file_name_with(name: &str, extension: &str) -> Result<String> {
    let name = name.trim();
    let bad = name.is_empty()
        || name.starts_with('.')
        || name.len() > 150
        || name.contains(['/', '\\', ':', '\0'])
        || name.chars().any(char::is_control)
        || !name.to_ascii_lowercase().ends_with(extension);
    if bad {
        return Err(format!("refusing the file name {name:?}"));
    }
    // Eternal: what else Windows refuses in a file name is replaced, so a
    // project named with `?` or `|`, or one called `con.jar`, still
    // installs there ("The filename syntax is incorrect").
    let mut name: String = name
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let reserved = ["CON", "PRN", "AUX", "NUL", "CLOCK$"]
        .iter()
        .any(|r| stem.eq_ignore_ascii_case(r))
        || (stem.len() == 4
            && matches!(stem.as_bytes()[3], b'1'..=b'9')
            && (stem[..3].eq_ignore_ascii_case("COM") || stem[..3].eq_ignore_ascii_case("LPT")));
    if reserved {
        name.insert(0, '_');
    }
    Ok(name)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads `source` into `part`, hashing as it goes, then renames `part` to
/// `dest` if the hash is `expected`. A bad file is deleted.
pub fn stream_to_file(
    mut source: impl Read,
    part: &Path,
    dest: &Path,
    expected: &Expected,
    max: u64,
    progress: &Progress,
) -> Result<()> {
    let result = stream_inner(&mut source, part, expected, max, progress);
    match result {
        Ok(()) => replace_file(part, dest).map_err(|e| {
            let _ = std::fs::remove_file(part);
            format!("Couldn't save the pack: {e}")
        }),
        Err(e) => {
            let _ = std::fs::remove_file(part);
            Err(e)
        }
    }
}

fn stream_inner(
    source: &mut impl Read,
    part: &Path,
    expected: &Expected,
    max: u64,
    progress: &Progress,
) -> Result<()> {
    let mut file =
        std::fs::File::create(part).map_err(|e| format!("Couldn't write the pack: {e}"))?;
    let mut sha1 = sha1::Sha1::new();
    let mut sha512 = sha2::Sha512::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let n = source
            .read(&mut buf)
            .map_err(|e| format!("Download failed: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > max {
            return Err("The download is larger than the 500 MB limit".into());
        }
        sha1.update(&buf[..n]);
        sha512.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| format!("Couldn't write the pack: {e}"))?;
        progress.done.store(total, Ordering::Relaxed);
    }
    file.flush()
        .map_err(|e| format!("Couldn't write the pack: {e}"))?;
    drop(file);
    let (got, want) = match expected {
        Expected::Sha512(want) => (hex(&sha512.finalize()), want),
        Expected::Sha1(want) => (hex(&sha1.finalize()), want),
    };
    if &got == want {
        Ok(())
    } else {
        Err("The download didn't match Modrinth's checksum, so it was thrown away".into())
    }
}

/// Renames `part` over `dest`; Windows can't rename onto a file, so there the
/// old one goes first.
fn replace_file(part: &Path, dest: &Path) -> std::io::Result<()> {
    // Eternal: retried while an antivirus scans the new file (Windows).
    match pomme_dirs::rename_retrying(part, dest) {
        Ok(()) => Ok(()),
        Err(_) if dest.exists() => {
            std::fs::remove_file(dest)?;
            pomme_dirs::rename_retrying(part, dest)
        }
        Err(e) => Err(e),
    }
}

/// The `.part` path for `dest`.
pub fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

/// Downloads `file` (a `.zip`) into `folder`, returning where it ended up.
pub fn download(file: &VersionFile, folder: &Path, progress: &Arc<Progress>) -> Result<PathBuf> {
    download_with(file, folder, progress, ".zip")
}

/// Eternal: [`download`] for a file ending in `extension`.
pub fn download_with(
    file: &VersionFile,
    folder: &Path,
    progress: &Arc<Progress>,
    extension: &str,
) -> Result<PathBuf> {
    let name = safe_file_name_with(&file.filename, extension)?;
    let expected = Expected::of(file)?;
    if file.size > MAX_BYTES {
        return Err("This file is larger than the 500 MB limit".into());
    }
    let url = client::checked_url(&file.url)?;
    std::fs::create_dir_all(folder).map_err(|e| format!("Couldn't make the folder: {e}"))?;
    let dest = folder.join(&name);
    let part = part_path(&dest);
    progress.total.store(file.size, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    let response = client::download_client()
        .get(url)
        .send()
        .map_err(|e| format!("Couldn't reach Modrinth's file server: {}", e.without_url()))?;
    if !response.status().is_success() {
        return Err(format!(
            "The file server answered {}",
            response.status().as_u16()
        ));
    }
    if let Some(len) = response.content_length() {
        if len > MAX_BYTES {
            return Err("This file is larger than the 500 MB limit".into());
        }
        progress.total.store(len, Ordering::Relaxed);
    }
    stream_to_file(response, &part, &dest, &expected, MAX_BYTES, progress)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Hashes;

    fn digest1(data: &[u8]) -> String {
        hex(&sha1::Sha1::digest(data))
    }
    fn digest512(data: &[u8]) -> String {
        hex(&sha2::Sha512::digest(data))
    }
    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("eternal-modrinth-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_matching_file_is_renamed_into_place() {
        let dir = scratch("ok");
        let data = b"PK pretend zip".to_vec();
        let dest = dir.join("Pack.zip");
        let part = part_path(&dest);
        let progress = Progress::default();
        stream_to_file(
            &data[..],
            &part,
            &dest,
            &Expected::Sha512(digest512(&data)),
            MAX_BYTES,
            &progress,
        )
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!part.exists());
        assert_eq!(progress.done.load(Ordering::Relaxed), data.len() as u64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sha1_is_checked_when_it_is_all_there_is() {
        let dir = scratch("sha1");
        let data = b"hello".to_vec();
        let dest = dir.join("A.zip");
        stream_to_file(
            &data[..],
            &part_path(&dest),
            &dest,
            &Expected::Sha1(digest1(&data)),
            MAX_BYTES,
            &Progress::default(),
        )
        .unwrap();
        assert!(dest.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_hash_leaves_nothing_behind_and_keeps_the_old_file() {
        let dir = scratch("bad");
        let dest = dir.join("Pack.zip");
        std::fs::write(&dest, b"old").unwrap();
        let part = part_path(&dest);
        let err = stream_to_file(
            &b"tampered"[..],
            &part,
            &dest,
            &Expected::Sha512(digest512(b"genuine")),
            MAX_BYTES,
            &Progress::default(),
        )
        .unwrap_err();
        assert!(err.contains("checksum"), "{err}");
        assert!(!part.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_size_cap_stops_the_download() {
        let dir = scratch("cap");
        let dest = dir.join("Big.zip");
        let data = vec![7u8; 1000];
        let err = stream_to_file(
            &data[..],
            &part_path(&dest),
            &dest,
            &Expected::Sha1(digest1(&data)),
            999,
            &Progress::default(),
        )
        .unwrap_err();
        assert!(err.contains("500 MB"));
        assert!(!dest.exists() && !part_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancel_stops_and_cleans_up() {
        let dir = scratch("cancel");
        let dest = dir.join("C.zip");
        let progress = Progress::default();
        progress.cancel.store(true, Ordering::Relaxed);
        assert!(
            stream_to_file(
                &b"x"[..],
                &part_path(&dest),
                &dest,
                &Expected::Sha1(digest1(b"x")),
                MAX_BYTES,
                &progress
            )
            .is_err()
        );
        assert!(!part_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_names_stay_in_the_folder() {
        assert_eq!(
            safe_file_name("Faithful 32x.zip").unwrap(),
            "Faithful 32x.zip"
        );
        for bad in [
            "",
            "../x.zip",
            "a/b.zip",
            "a\\b.zip",
            ".hidden.zip",
            "x.jar",
            "x.exe",
            "C:x.zip",
            "a\nb.zip",
        ] {
            assert!(safe_file_name(bad).is_err(), "{bad:?}");
        }
        // What only Windows refuses is made safe rather than refused.
        assert_eq!(
            safe_file_name("Why? |Pack|.zip").unwrap(),
            "Why_ _Pack_.zip"
        );
        assert_eq!(safe_file_name_with("con.jar", ".jar").unwrap(), "_con.jar");
        assert_eq!(
            safe_file_name_with("LPT1.v2.jar", ".jar").unwrap(),
            "_LPT1.v2.jar"
        );
        assert_eq!(
            safe_file_name_with("console.jar", ".jar").unwrap(),
            "console.jar"
        );
        // A server's mods: `+` in a version is fine, a zip isn't.
        assert_eq!(
            safe_file_name_with("fabric-api-0.169.4+26.4.1.jar", ".jar").unwrap(),
            "fabric-api-0.169.4+26.4.1.jar"
        );
        assert!(safe_file_name_with("x.zip", ".jar").is_err());
        assert!(safe_file_name_with("../x.jar", ".jar").is_err());
    }

    #[test]
    fn the_stronger_hash_is_preferred_and_none_is_refused() {
        let file = |sha1: Option<&str>, sha512: Option<&str>| VersionFile {
            hashes: Hashes {
                sha1: sha1.map(Into::into),
                sha512: sha512.map(Into::into),
            },
            url: String::new(),
            filename: "a.zip".into(),
            primary: true,
            size: 1,
        };
        assert_eq!(
            Expected::of(&file(Some("AA"), Some("BB"))).unwrap(),
            Expected::Sha512("bb".into())
        );
        assert_eq!(
            Expected::of(&file(Some("AA"), None)).unwrap(),
            Expected::Sha1("aa".into())
        );
        assert!(Expected::of(&file(None, Some(" "))).is_err());
    }

    #[test]
    fn part_files_sit_beside_their_pack() {
        assert_eq!(
            part_path(Path::new("/x/Pack.zip")),
            PathBuf::from("/x/Pack.zip.part")
        );
    }

    #[test]
    fn downloads_refuse_other_hosts_before_any_request() {
        let file = VersionFile {
            hashes: Hashes {
                sha1: Some("aa".into()),
                sha512: None,
            },
            url: "https://evil.example/a.zip".into(),
            filename: "a.zip".into(),
            primary: true,
            size: 1,
        };
        let dir = scratch("host");
        let err = download(&file, &dir, &Arc::new(Progress::default())).unwrap_err();
        assert!(err.contains("only from"), "{err}");
        let mut big = file.clone();
        big.url = "https://cdn.modrinth.com/a.zip".into();
        big.size = MAX_BYTES + 1;
        assert!(
            download(&big, &dir, &Arc::new(Progress::default()))
                .unwrap_err()
                .contains("500 MB")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
