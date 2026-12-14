// Eternal: sha1 of the packs in a folder, kept by path, size and mtime so a
// pack that hasn't changed is never read twice in a session. Runs on a
// worker. GPL-3.0-or-later.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use sha1::Digest as _;

#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
    sha1: String,
}

static CACHE: Mutex<Option<HashMap<PathBuf, Stamp>>> = Mutex::new(None);

/// The sha1 of the file at `path`, from the cache when its size and mtime
/// are as they were.
pub(crate) fn sha1_of(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let (size, modified) = (meta.len(), meta.modified().ok());
    if let Some(hit) = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|c| c.get(path))
        .filter(|s| s.size == size && s.modified == modified)
    {
        return Some(hit.sha1.clone());
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = sha1::Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let sha1: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(
            path.to_owned(),
            Stamp {
                size,
                modified,
                sha1: sha1.clone(),
            },
        );
    Some(sha1)
}

/// Every `.zip` file directly in `dir` with its sha1: `(file name, sha1)`.
pub(crate) fn hash_folder(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let is_zip = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if !is_zip {
            continue;
        }
        if let (Some(name), Some(sha1)) = (
            path.file_name().map(|n| n.to_string_lossy().into_owned()),
            sha1_of(&path),
        ) {
            out.push((name, sha1));
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_zips_and_caches_by_stamp() {
        let dir =
            std::env::temp_dir().join(format!("eternal-modrinth-hash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.zip"), b"abc").unwrap();
        std::fs::write(dir.join("notes.txt"), b"abc").unwrap();
        std::fs::create_dir_all(dir.join("folder.zip")).unwrap();
        let hashes = hash_folder(&dir);
        assert_eq!(
            hashes,
            vec![(
                "a.zip".to_owned(),
                "a9993e364706816aba3e25717850c26c9cd0d89d".to_owned()
            )]
        );
        // Same size and mtime: the cache answers, even if the bytes changed
        // behind its back, which is what the stamp promises.
        let stamp_before = CACHE
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .get(&dir.join("a.zip"))
            .cloned();
        assert!(stamp_before.is_some());
        // A different size is a miss.
        std::fs::write(dir.join("a.zip"), b"abcd").unwrap();
        assert_ne!(
            sha1_of(&dir.join("a.zip")).unwrap(),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert!(sha1_of(&dir.join("missing.zip")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
