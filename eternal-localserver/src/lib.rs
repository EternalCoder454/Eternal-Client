//! Eternal: singleplayer worlds run by a real server in its own process,
//! downloaded on first use so the client stays small.
//!
//! - [`ServerKind`]: Fabric (the default), Paper, Pumpkin, or SteelMC built
//!   into the client.
//! - [`catalog`]: which game versions each offers (26.3 and later) and where
//!   its server comes from.
//! - [`java`]: the Java a version needs, found on the system or downloaded from
//!   Adoptium.
//! - [`world`]: a world's server settings (`eternal-server.json`): kind,
//!   version, Java arguments, server-side mods.
//! - [`process`]: starting the server, waiting for it to be ready, stopping it.

pub mod addons;
pub mod catalog;
pub mod java;
pub mod process;
pub mod properties;
pub mod tuning;
pub mod world;

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Which server runs a singleplayer world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerKind {
    /// Vanilla with the Fabric loader, for Fabric server-side mods.
    #[default]
    Fabric,
    /// PaperMC, for Bukkit/Paper plugins.
    Paper,
    /// Pumpkin, a server written in Rust (its own feature set).
    Pumpkin,
    /// SteelMC, built into the client (no download).
    Steel,
}

impl ServerKind {
    pub const ALL: [Self; 4] = [Self::Fabric, Self::Paper, Self::Pumpkin, Self::Steel];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fabric => "Fabric",
            Self::Paper => "Paper",
            Self::Pumpkin => "Pumpkin",
            Self::Steel => "SteelMC (built in)",
        }
    }

    /// Whether it runs on Java (and so needs [`java`]).
    pub fn needs_java(self) -> bool {
        matches!(self, Self::Fabric | Self::Paper)
    }

    /// Whether it runs out of process from a download.
    pub fn downloaded(self) -> bool {
        self != Self::Steel
    }

    /// The Modrinth project type and loader its add-ons are listed under.
    pub fn modrinth(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Fabric => Some(("mod", "fabric")),
            Self::Paper => Some(("plugin", "paper")),
            Self::Pumpkin | Self::Steel => None,
        }
    }

    /// The folder its add-ons go in, inside the server folder.
    pub fn addon_dir(self) -> Option<&'static str> {
        match self {
            Self::Fabric => Some("mods"),
            Self::Paper => Some("plugins"),
            Self::Pumpkin | Self::Steel => None,
        }
    }

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|k| *k == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

impl fmt::Display for ServerKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Where downloads are kept: one copy of each server and Java, shared by
/// every world.
#[derive(Clone, Debug)]
pub struct Cache {
    pub root: PathBuf,
}

impl Cache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `<root>/servers/<kind>/<version>/`.
    pub fn server_dir(&self, kind: ServerKind, version: &str) -> PathBuf {
        self.root
            .join("servers")
            .join(format!("{kind:?}").to_lowercase())
            .join(sanitize(version))
    }

    /// `<root>/java/<major>/`.
    pub fn java_dir(&self, major: u32) -> PathBuf {
        self.root.join("java").join(major.to_string())
    }
}

/// A path component made of `version` (letters, digits, `.`, `-`, `+`, `_`).
pub fn sanitize(version: &str) -> String {
    version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The oldest game version offered: 26.3.
pub const OLDEST: (u32, u32) = (26, 3);

/// `26.4`, `26.4.1`, `27.1` as numbers; snapshots and pre-releases are
/// `None` (only releases are offered).
pub fn release_number(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = match parts.next() {
        Some(p) => p.parse().ok()?,
        None => 0,
    };
    parts.next().is_none().then_some((major, minor, patch))
}

/// Whether `version` is a release of 26.3 or later.
pub fn offered(version: &str) -> bool {
    release_number(version).is_some_and(|(a, b, _)| (a, b) >= OLDEST)
}

/// Newest first.
pub fn sort_versions(versions: &mut Vec<String>) {
    versions.retain(|v| offered(v));
    versions.sort_by_key(|v| std::cmp::Reverse(release_number(v)));
    versions.dedup();
}

thread_local! {
    /// Eternal: set by [`cancel_downloads_with`]: this thread's downloads stop
    /// once it is.
    static CANCEL: std::cell::RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> =
        const { std::cell::RefCell::new(None) };
}

/// Eternal: makes this thread's [`download`]s give up once `flag` is set:
/// a world closed while its Java or server was still downloading went on
/// downloading in the background.
pub fn cancel_downloads_with(flag: std::sync::Arc<std::sync::atomic::AtomicBool>) {
    CANCEL.with(|c| *c.borrow_mut() = Some(flag));
}

fn cancelled() -> bool {
    CANCEL.with(|c| {
        c.borrow()
            .as_ref()
            .is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed))
    })
}

/// Downloads `url` to `path` (through a `.part` file, so a cut download is
/// never taken for a whole one), checking `sha` when given (`sha1:` or
/// `sha256:` hex). `progress` gets (bytes so far, total if known).
pub fn download(
    url: &str,
    path: &Path,
    sha: Option<&str>,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), String> {
    use std::io::{Read, Write};

    use sha2::Digest as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let client = http();
    let mut response = client
        .get(url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|e| format!("{url}: {e}"))?;
    let total = response.content_length();
    // Eternal: a name of its own, so two starts (a world reopened while the
    // last one still downloads) don't write one file.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let part = path.with_extension(format!("{}{nanos}.part", std::process::id()));
    let mut file = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let mut sha1 = sha1::Sha1::new();
    let mut sha256 = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        if cancelled() {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return Err("Cancelled".to_owned());
        }
        let n = response.read(&mut buf).map_err(|e| format!("{url}: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("{}: {e}", part.display()))?;
        sha1.update(&buf[..n]);
        sha256.update(&buf[..n]);
        done += n as u64;
        progress(done, total);
    }
    drop(file);
    if let Some(expected) = sha {
        let got = match expected.split_once(':') {
            Some(("sha1", _)) => hex(&sha1.finalize()),
            _ => hex(&sha256.finalize()),
        };
        let want = expected.rsplit(':').next().unwrap_or(expected);
        if !got.eq_ignore_ascii_case(want) {
            let _ = std::fs::remove_file(&part);
            return Err(format!("{url}: checksum mismatch"));
        }
    }
    // Eternal: retried while an antivirus scans the new file (Windows).
    pomme_dirs::rename_retrying(&part, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// GETs `url` as JSON.
pub fn get_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, String> {
    http()
        .get(url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(reqwest::blocking::Response::json)
        .map_err(|e| format!("{url}: {e}"))
}

fn http() -> &'static reqwest::blocking::Client {
    static CLIENT: std::sync::OnceLock<reqwest::blocking::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        eternal_http::blocking_builder()
            .user_agent(concat!("EternalClient/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(std::time::Duration::from_secs(15))
            .timeout(std::time::Duration::from_secs(600))
            .build()
            .expect("the HTTP client builds")
    })
}

/// Eternal: a start or download failure said for players: the common
/// causes in plain words, anything naming a file or URL replaced by a
/// pointer to the log (where the caller writes `raw`). Messages already
/// written for players pass through.
pub fn plain_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if has(&[
        "no space left",
        "os error 28",
        "os error 112",
        "not enough space",
        "disk full",
    ]) {
        "Not enough disk space. Free some space and try again.".into()
    } else if has(&[
        "permission denied",
        "access is denied",
        "os error 13",
        "os error 5)",
    ]) {
        "Eternal Client wasn't allowed to write the world's files. Check the folder's \
         permissions, or whether an antivirus is blocking it."
            .into()
    } else if has(&[
        "error sending request",
        "dns error",
        "failed to lookup",
        "connection refused",
        "timed out",
        "tls",
        "certificate",
    ]) {
        "Couldn't download what the world needs. Check your internet connection and try again."
            .into()
    } else if has(&["http status", "status code", "404", "503", "502"]) {
        "The download server didn't answer properly. Try again later.".into()
    } else if raw.contains('/') || raw.contains('\\') || has(&["os error", "http"]) {
        "The world couldn't start. The details are in the game's log.".into()
    } else {
        raw.to_owned()
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_failures_are_said_plainly() {
        assert_eq!(
            plain_error("/home/a/server.jar: No space left on device (os error 28)"),
            "Not enough disk space. Free some space and try again."
        );
        assert!(plain_error("C:\\x\\y: Access is denied. (os error 5)").contains("allowed"));
        assert!(
            plain_error("https://meta.fabricmc.net/x: error sending request for url")
                .contains("internet")
        );
        assert!(plain_error("/srv/w: Is a directory (os error 21)").contains("log"));
        let written = "Java 21 or newer is needed to run this server.";
        assert_eq!(plain_error(written), written);
    }

    #[test]
    fn only_releases_from_26_3_are_offered() {
        for v in ["26.3", "26.4", "26.4.1", "27.1"] {
            assert!(offered(v), "{v}");
        }
        for v in ["26.2", "1.21.11", "26.4-pre1", "26w10a", "26.4-rc1", "abc"] {
            assert!(!offered(v), "{v}");
        }
        let mut v = vec![
            "26.3".into(),
            "26.4.1".into(),
            "1.21.5".into(),
            "26.4".into(),
            "26.4".into(),
        ];
        sort_versions(&mut v);
        assert_eq!(v, ["26.4.1", "26.4", "26.3"]);
    }

    #[test]
    fn kinds_cycle_and_name_their_folders() {
        assert_eq!(ServerKind::default(), ServerKind::Fabric);
        assert_eq!(ServerKind::Steel.next(), ServerKind::Fabric);
        let cache = Cache::new("/c");
        assert_eq!(
            cache.server_dir(ServerKind::Paper, "26.4"),
            Path::new("/c/servers/paper/26.4")
        );
        assert_eq!(sanitize("26.4/../x"), "26.4_.._x");
    }
}
