use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// A server's pack push: vanilla `ServerPackManager.ServerPackData` before
/// it downloads.
pub struct ServerPackRequest {
    pub id: uuid::Uuid,
    pub url: String,
    pub hash: String,
}

/// Eternal: vanilla `DownloadedPackSource.createDownloadHeaders`: who is
/// asking, sent with every pack download. Some hosts (Wynncraft's) refuse a
/// request without them with 403 Forbidden.
#[derive(Clone, Debug)]
pub struct PackHeaders {
    pub username: String,
    pub uuid: uuid::Uuid,
    /// The game version, e.g. `26.4`.
    pub version: String,
    /// The client's resource pack format, when the installation names one.
    pub pack_format: Option<String>,
}

impl PackHeaders {
    fn pairs(&self) -> Vec<(&'static str, String)> {
        let mut pairs = vec![
            ("X-Minecraft-Username", self.username.clone()),
            ("X-Minecraft-UUID", self.uuid.simple().to_string()),
            ("X-Minecraft-Version", self.version.clone()),
            ("X-Minecraft-Version-ID", self.version.clone()),
            ("User-Agent", format!("Minecraft Java/{}", self.version)),
        ];
        if let Some(format) = &self.pack_format {
            pairs.push(("X-Minecraft-Pack-Format", format.clone()));
        }
        pairs
    }
}

/// Vanilla `DownloadedPackSource.MAX_PACK_SIZE_BYTES`.
const MAX_DOWNLOAD_BYTES: u64 = 250 * 1024 * 1024;

/// Vanilla `HttpUtil.downloadFile`: the pack's ZIP under `cache_dir`, named by
/// its content's SHA-1. A cached copy is reused only once its hash checks out;
/// otherwise the download goes to a temporary file that is moved into place,
/// so a partial download never takes the name. As in vanilla's
/// `DownloadedPackSource.tryParseSha1Hash`, a hash that isn't 40 hex digits
/// counts as none.
// Eternal: the cache keeps its 20 newest packs ([`prune_cache`]); vanilla's
// `DownloadQueue` also keeps an event log, which isn't kept here.
pub fn download_server_pack(
    cache_dir: &Path,
    url: &str,
    hash: &str,
    headers: &PackHeaders,
) -> Result<PathBuf, PackDownloadError> {
    let hash = parse_sha1(hash);
    if let Some(hash) = &hash {
        let cached = cache_dir.join(hash);
        if file_has_hash(&cached, hash) {
            tracing::info!("Returning cached file since actual hash matches requested");
            // Used now, for the cache's newest-first pruning (the stamp's
            // time; the pack's own would void the stamp).
            remember_verified(&cached, hash);
            if let Some(downloads) = cache_dir.parent() {
                prune_cache(downloads, KEPT_PACKS, &cached);
            }
            return Ok(cached);
        }
    }

    std::fs::create_dir_all(cache_dir).map_err(PackDownloadError::Write)?;
    let mut download = tempfile::Builder::new()
        .prefix("download")
        .suffix(".tmp")
        .tempfile_in(cache_dir)
        .map_err(PackDownloadError::Write)?;
    let actual = fetch_into(url, headers, download.as_file_mut())?;
    if let Some(expected) = hash
        && actual != expected
    {
        return Err(PackDownloadError::HashMismatch { expected, actual });
    }
    let path = cache_dir.join(&actual);
    if !file_has_hash(&path, &actual) {
        download
            .persist(&path)
            .map_err(|error| PackDownloadError::Write(error.error))?;
        remember_verified(&path, &actual);
    }
    if let Some(downloads) = cache_dir.parent() {
        prune_cache(downloads, KEPT_PACKS, &path);
    }
    Ok(path)
}

/// Vanilla `DownloadCacheCleaner`'s count.
const KEPT_PACKS: usize = 20;

/// Eternal: vanilla `DownloadCacheCleaner`: of the packs under
/// `downloads/<pack id>/<sha1>`, all but the `keep` most recently used are
/// deleted (never `current`), and emptied pack folders with them. Without
/// it every version of every server's pack (up to 250 MB each) stayed.
pub fn prune_cache(downloads: &Path, keep: usize, current: &Path) {
    let Ok(dirs) = std::fs::read_dir(downloads) else {
        return;
    };
    let mut packs = Vec::new();
    for dir in dirs.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let Ok(files) = std::fs::read_dir(&dir) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            let is_pack = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| parse_sha1(n).is_some());
            let used = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
            if is_pack && let Some(modified) = used(&path) {
                packs.push((
                    modified.max(used(&verified_path(&path)).unwrap_or(modified)),
                    path,
                ));
            }
        }
    }
    packs.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in packs.into_iter().skip(keep) {
        if path == current {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            let _ = std::fs::remove_file(verified_path(&path));
            tracing::info!(path = %path.display(), "Removed an old server pack download");
            if let Some(dir) = path.parent() {
                // Only goes if empty.
                let _ = std::fs::remove_dir(dir);
            }
        }
    }
}

/// Streams a response into `out`, failing past vanilla's size cap whether or
/// not the server sent a Content-Length. Returns the bytes' SHA-1.
fn fetch_into(
    url: &str,
    headers: &PackHeaders,
    out: &mut File,
) -> Result<String, PackDownloadError> {
    // Eternal: the blocking client's default is 30 s for the whole request,
    // body included: about 37 MB on a 10 Mbit/s line, where server packs are
    // often 50-200 MB (and a failed pack gets players kicked).
    let mut response = eternal_http::blocking_builder()
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(30 * 60))
        .build()
        .and_then(|client| {
            let mut request = client.get(url);
            for (name, value) in headers.pairs() {
                request = request.header(name, value);
            }
            request.send()
        })
        .map_err(|error| PackDownloadError::Download(error.without_url()))?;
    // `HttpURLConnection.getInputStream` throws on an error status.
    let status = response.status();
    if status.is_client_error() || status.is_server_error() {
        return Err(PackDownloadError::UnexpectedStatus(status));
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_DOWNLOAD_BYTES)
    {
        return Err(PackDownloadError::DownloadTooLarge);
    }
    copy_hashed(&mut response, out, MAX_DOWNLOAD_BYTES)
}

/// Vanilla `HttpUtil.downloadAndHash`.
fn copy_hashed(
    input: &mut impl Read,
    out: &mut impl Write,
    max_bytes: u64,
) -> Result<String, PackDownloadError> {
    use sha1::Digest;
    // Eternal: `sha1` uses the CPU's SHA instructions (66 ms for 200 MB
    // here, against 160 ms for `sha1_smol`).
    let mut hasher = sha1::Sha1::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut read_so_far = 0u64;
    loop {
        let count = input.read(&mut buffer).map_err(PackDownloadError::Read)?;
        if count == 0 {
            use std::fmt::Write as _;
            let mut hex = String::with_capacity(40);
            for byte in hasher.finalize() {
                let _ = write!(hex, "{byte:02x}");
            }
            return Ok(hex);
        }
        read_so_far += count as u64;
        if read_so_far > max_bytes {
            return Err(PackDownloadError::DownloadTooLarge);
        }
        hasher.update(&buffer[..count]);
        out.write_all(&buffer[..count])
            .map_err(PackDownloadError::Write)?;
    }
}

/// Vanilla `HttpUtil.checkExistingFile`.
fn file_has_hash(path: &Path, hash: &str) -> bool {
    if verified_unchanged(path, hash) {
        return true;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let actual = copy_hashed(&mut file, &mut io::sink(), u64::MAX);
    match actual {
        Ok(actual) if actual == hash => {
            remember_verified(path, hash);
            true
        }
        Ok(actual) => {
            tracing::warn!(
                "Mismatched hash of file {}, expected {hash} but found {actual}",
                path.display()
            );
            false
        }
        Err(error) => {
            tracing::warn!("Failed to check cached file {}: {error}", path.display());
            false
        }
    }
}

/// Eternal: a pack's size and modification time when its hash last checked
/// out, beside it as `<hash>.verified`. A rejoin then trusts an unchanged
/// file instead of reading and hashing all of it again (up to 250 MB;
/// vanilla `checkExistingFile` hashes every time).
fn verified_stamp(path: &Path, hash: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{} {modified} {hash}", meta.len()))
}

fn verified_path(path: &Path) -> PathBuf {
    path.with_extension("verified")
}

fn verified_unchanged(path: &Path, hash: &str) -> bool {
    match (
        verified_stamp(path, hash),
        std::fs::read_to_string(verified_path(path)),
    ) {
        (Some(now), Ok(then)) => now == then,
        _ => false,
    }
}

fn remember_verified(path: &Path, hash: &str) {
    if let Some(stamp) = verified_stamp(path, hash) {
        let _ = std::fs::write(verified_path(path), stamp);
    }
}

fn parse_sha1(hash: &str) -> Option<String> {
    (hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| hash.to_ascii_lowercase())
}

#[derive(Debug, thiserror::Error)]
pub enum PackDownloadError {
    #[error("download failed: {0}")]
    Download(#[source] reqwest::Error),
    #[error("download returned HTTP {0}")]
    UnexpectedStatus(reqwest::StatusCode),
    #[error("reading the download failed: {0}")]
    Read(#[source] io::Error),
    #[error("download exceeds the {MAX_DOWNLOAD_BYTES}-byte limit")]
    DownloadTooLarge,
    #[error("SHA-1 hash mismatch (expected {expected}, got {actual})")]
    HashMismatch { expected: String, actual: String },
    #[error("writing the download failed: {0}")]
    Write(#[source] io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eternal: vanilla's download headers, the UUID without dashes.
    #[test]
    fn pack_downloads_say_who_is_asking() {
        let headers = PackHeaders {
            username: "Tester".into(),
            uuid: uuid::Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef),
            version: "26.4".into(),
            pack_format: Some("84.0".into()),
        };
        let pairs = headers.pairs();
        let get = |name| {
            pairs
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("User-Agent"), Some("Minecraft Java/26.4"));
        assert_eq!(get("X-Minecraft-Username"), Some("Tester"));
        assert_eq!(
            get("X-Minecraft-UUID"),
            Some("0123456789abcdef0123456789abcdef")
        );
        assert_eq!(get("X-Minecraft-Version-ID"), Some("26.4"));
        assert_eq!(get("X-Minecraft-Pack-Format"), Some("84.0"));
    }

    /// Only a valid SHA-1 can select an existing cache file.
    #[test]
    fn only_a_sha1_hash_is_used() {
        let upper = "0123456789ABCDEF0123456789abcdef01234567";
        assert_eq!(parse_sha1(upper), Some(upper.to_ascii_lowercase()));
        for bad in [
            "",
            "..",
            "../../etc",
            "0123",
            &format!("{upper}0"),
            &upper.replace('A', "/"),
        ] {
            assert_eq!(parse_sha1(bad), None, "{bad}");
        }
    }

    /// The size cap applies to the stream itself, past the last byte allowed.
    #[test]
    fn copy_limits_bytes_and_hashes_them() {
        let mut out = Vec::new();
        let hash = copy_hashed(&mut &b"pack"[..], &mut out, 4).unwrap();
        assert_eq!(out, b"pack");
        assert_eq!(hash, sha1_smol::Sha1::from(b"pack").digest().to_string());
        assert!(matches!(
            copy_hashed(&mut &b"pack!"[..], &mut Vec::new(), 4),
            Err(PackDownloadError::DownloadTooLarge)
        ));
    }

    /// A cached file is reused only when its contents still match the hash.
    #[test]
    fn a_cached_file_must_match_its_hash() {
        let cache = tempfile::tempdir().unwrap();
        let hash = sha1_smol::Sha1::from(b"pack").digest().to_string();
        let path = cache.path().join(&hash);
        assert!(!file_has_hash(&path, &hash));
        std::fs::write(&path, b"pack").unwrap();
        assert!(file_has_hash(&path, &hash));
        std::fs::write(&path, b"tampered").unwrap();
        assert!(!file_has_hash(&path, &hash));
    }

    /// Eternal: a checked file is trusted while its size and time stay;
    /// any change to either hashes it again.
    #[test]
    fn a_verified_file_is_not_hashed_again_until_it_changes() {
        let cache = tempfile::tempdir().unwrap();
        let hash = sha1_smol::Sha1::from(b"pack").digest().to_string();
        let path = cache.path().join(&hash);
        std::fs::write(&path, b"pack").unwrap();
        assert!(!verified_unchanged(&path, &hash));
        assert!(file_has_hash(&path, &hash));
        assert!(verified_unchanged(&path, &hash));
        // Same size, new contents and time: checked again, and refused.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&path, b"kcap").unwrap();
        assert!(!verified_unchanged(&path, &hash));
        assert!(!file_has_hash(&path, &hash));
    }
}

#[cfg(test)]
mod prune_tests {
    use super::*;

    #[test]
    fn the_cache_keeps_its_newest_packs_and_the_current_one() {
        let root = std::env::temp_dir().join(format!("eternal-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut paths = Vec::new();
        for i in 0..5u32 {
            let dir = root.join(format!("pack{i}"));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("{i:040x}"));
            std::fs::write(&path, b"zip").unwrap();
            let when = std::time::SystemTime::UNIX_EPOCH
                + std::time::Duration::from_secs(1_000 + u64::from(i));
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(when)
                .unwrap();
            paths.push(path);
        }
        std::fs::write(root.join("pack0").join("notes.txt"), b"kept").unwrap();
        prune_cache(&root, 2, &paths[0]);
        let left: Vec<bool> = paths.iter().map(|p| p.exists()).collect();
        assert_eq!(left, [true, false, false, true, true]);
        assert!(!root.join("pack1").exists(), "an emptied folder goes");
        assert!(
            root.join("pack0").join("notes.txt").exists(),
            "other files stay"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
