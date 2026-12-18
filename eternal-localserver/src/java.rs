//! The Java a game version's server needs: Mojang's version file names the
//! major version; a matching Java on the system is used, else Adoptium's
//! Temurin JRE is downloaded once into the cache.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::{Cache, download, get_json};

const MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const ADOPTIUM: &str = "https://api.adoptium.net/v3/assets/latest";

/// The Java major version `game_version`'s server runs on.
pub fn required_major(game_version: &str) -> Result<u32, String> {
    #[derive(Deserialize)]
    struct Manifest {
        versions: Vec<ManifestEntry>,
    }
    #[derive(Deserialize)]
    struct ManifestEntry {
        id: String,
        url: String,
    }
    #[derive(Deserialize)]
    struct VersionFile {
        #[serde(rename = "javaVersion")]
        java_version: Option<JavaVersion>,
    }
    #[derive(Deserialize)]
    struct JavaVersion {
        #[serde(rename = "majorVersion")]
        major_version: u32,
    }
    let manifest: Manifest = get_json(MANIFEST)?;
    let entry = manifest
        .versions
        .iter()
        .find(|v| v.id == game_version)
        .ok_or_else(|| format!("Mojang lists no version {game_version}"))?;
    let file: VersionFile = get_json(&entry.url)?;
    Ok(file
        .java_version
        .map_or(FALLBACK_MAJOR, |j| j.major_version))
}

/// Eternal: [`required_major`], remembered per version in the cache: a
/// version's Java never changes, and asking Mojang on every world open
/// kept a slow or offline connection on "Finding Java" for its timeouts.
pub fn required_major_cached(cache: &Cache, game_version: &str) -> u32 {
    let file = cache
        .root
        .join("java")
        .join(format!("required-{}.txt", crate::sanitize(game_version)));
    if let Some(major) = std::fs::read_to_string(&file)
        .ok()
        .and_then(|s| s.trim().parse().ok())
    {
        return major;
    }
    match required_major(game_version) {
        Ok(major) => {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&file, major.to_string());
            major
        }
        Err(error) => {
            tracing::warn!(%error, "Couldn't read which Java {game_version} needs; using {FALLBACK_MAJOR}");
            FALLBACK_MAJOR
        }
    }
}

/// What 26.x needs, for when Mojang's files can't be read.
pub const FALLBACK_MAJOR: u32 = 25;

/// A Java of `major` (or newer, within reason): the cached download, then
/// `JAVA_HOME`, then `java` on the path; downloads Temurin when none fits.
pub fn find_or_download(
    cache: &Cache,
    major: u32,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<PathBuf, String> {
    let dir = cache.java_dir(major);
    let marker = dir.join(DOES_NOT_RUN);
    let mut kept_broken = false;
    if let Some(java) = find_in(&dir) {
        if let Some(java) = runnable(&java) {
            let _ = std::fs::remove_file(&marker);
            return Ok(java);
        }
        // Eternal: one that no longer runs (an antivirus quarantined a
        // library, a cleaner took part of the folder) is downloaded again
        // instead of failing every start; but one that never ran after its
        // download is kept, not downloaded again at every world opened.
        if marker.exists() {
            kept_broken = true;
        } else {
            tracing::warn!(
                "The downloaded Java at {} doesn't run; downloading it again",
                dir.display()
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    let candidates = std::env::var_os("JAVA_HOME")
        .map(|home| Path::new(&home).join("bin").join(JAVA_EXE))
        .into_iter()
        .chain(std::iter::once(PathBuf::from(JAVA_EXE)));
    for java in candidates {
        if version_of(&java).is_some_and(|v| v == major) {
            return Ok(java);
        }
    }
    if kept_broken {
        return Err(does_not_run(&dir, major));
    }
    download_temurin(&dir, major, progress)?;
    let java =
        find_in(&dir).ok_or_else(|| format!("The Java {major} download has no {JAVA_EXE}"))?;
    runnable(&java).ok_or_else(|| {
        let _ = std::fs::write(&marker, "");
        does_not_run(&dir, major)
    })
}

/// Eternal: beside a downloaded Java that never ran.
const DOES_NOT_RUN: &str = ".does-not-run";

/// Eternal: why a downloaded Java may not run, for the player.
fn does_not_run(dir: &Path, major: u32) -> String {
    format!(
        "The downloaded Java {major} at {} won't run. On Windows this happens when the \
         folder's path has letters outside Windows' language setting (often the user \
         name), or when a school or work PC blocks programs there. Installing Java \
         {major} yourself (and setting JAVA_HOME to it) works around it.",
        dir.display()
    )
}

/// Eternal: `java`, or on Windows its short (8.3) path, whichever runs:
/// Java's launcher finds its own files through the code page, so a user
/// name outside it (张伟 on an English Windows) became `?`s.
fn runnable(java: &Path) -> Option<PathBuf> {
    if version_of(java).is_some() {
        return Some(java.to_owned());
    }
    #[cfg(windows)]
    if let Some(short) = short_path(java)
        && short != java
        && version_of(&short).is_some()
    {
        tracing::info!("Running Java by its short path {}", short.display());
        return Some(short);
    }
    None
}

/// Eternal: Windows' short (8.3) form of `path`, where the volume keeps one.
#[cfg(windows)]
fn short_path(path: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buffer = vec![0u16; 1024];
    // SAFETY: `wide` is NUL-terminated and `buffer` holds `len` units.
    let len = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetShortPathNameW(
            wide.as_ptr(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
        )
    } as usize;
    (len > 0 && len < buffer.len())
        .then(|| PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len])))
}

#[cfg(windows)]
const JAVA_EXE: &str = "java.exe";
#[cfg(not(windows))]
const JAVA_EXE: &str = "java";

/// `<dir>/<one folder>/bin/java`, as Temurin's archives unpack.
fn find_in(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let java = e.path().join("bin").join(JAVA_EXE);
        java.is_file().then_some(java)
    })
}

/// The major version `java -version` reports.
pub fn version_of(java: &Path) -> Option<u32> {
    let mut command = Command::new(java);
    command.arg("-version");
    // Eternal: no console window flashing up on Windows.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // Eternal: at most 10 s; a Java that hangs (a broken install waiting on
    // a dialog, a network drive) held the world's start forever.
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().ok()?;
    let mut stderr = child.stderr.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stderr, &mut text);
        text
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                tracing::warn!("{} -version didn't answer in 10 s", java.display());
                return None;
            }
        }
    }
    parse_major(&String::from_utf8_lossy(&reader.join().ok()?))
}

/// `openjdk version "25.0.1" 2025-10-21` → 25; `"1.8.0_402"` → 8.
/// Eternal: from the version line, so a `Picked up JAVA_TOOL_OPTIONS: "…"`
/// line printed first isn't read as the version.
pub fn parse_major(text: &str) -> Option<u32> {
    let line = text
        .lines()
        .find(|l| l.contains(" version \""))
        .unwrap_or(text);
    let quoted = line.split('"').nth(1)?;
    let mut parts = quoted.split(['.', '_', '-', '+']);
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

#[derive(Deserialize)]
struct Asset {
    binary: Binary,
}

#[derive(Deserialize)]
struct Binary {
    package: Package,
}

#[derive(Deserialize)]
struct Package {
    link: String,
    checksum: Option<String>,
    name: String,
}

/// Adoptium's query for a JRE on this system.
fn adoptium_url(major: u32, os: &str, arch: &str) -> Option<String> {
    let os = match os {
        "linux" => "linux",
        // Eternal: musl's C library, which a glibc Java can't start on.
        "alpine-linux" => "alpine-linux",
        "windows" => "windows",
        "macos" => "mac",
        _ => return None,
    };
    let arch = match arch {
        "x86_64" => "x64",
        "aarch64" => "aarch64",
        _ => return None,
    };
    Some(format!(
        "{ADOPTIUM}/{major}/hotspot?architecture={arch}&image_type=jre&os={os}&vendor=eclipse"
    ))
}

fn download_temurin(
    dir: &Path,
    major: u32,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), String> {
    let os = if std::env::consts::OS == "linux" && musl_system() {
        "alpine-linux"
    } else {
        std::env::consts::OS
    };
    let url = adoptium_url(major, os, std::env::consts::ARCH)
        .ok_or("Adoptium has no Java for this system")?;
    let assets: Vec<Asset> = get_json(&url)?;
    let package = &assets
        .first()
        .ok_or_else(|| format!("Adoptium has no Java {major} JRE"))?
        .binary
        .package;
    let archive = dir.with_extension(if package.name.ends_with(".zip") {
        "zip"
    } else {
        "tar.gz"
    });
    let sha = package.checksum.as_ref().map(|s| format!("sha256:{s}"));
    download(&package.link, &archive, sha.as_deref(), progress)?;
    // Eternal: unpacked beside it and renamed in whole: a game closed
    // part-way left `bin/java` without its libraries, which `find_in`
    // then accepted for good and every server start failed.
    let part = dir.with_extension("part");
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let result = if package.name.ends_with(".zip") {
        unzip(&archive, &part)
    } else {
        // Every system Temurin ships a .tar.gz for has `tar`.
        let status = Command::new("tar")
            .arg("-xzf")
            .arg(&archive)
            .arg("-C")
            .arg(&part)
            .status()
            .map_err(|e| format!("tar: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("tar failed: {status}"))
        }
    };
    let _ = std::fs::remove_file(&archive);
    result
        .and_then(|()| {
            let _ = std::fs::remove_dir_all(dir);
            pomme_dirs::rename_retrying(&part, dir).map_err(|e| format!("{}: {e}", dir.display()))
        })
        .inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&part);
        })
}

/// Eternal: whether this Linux runs on musl (Alpine and others), by its
/// dynamic loader's name.
fn musl_system() -> bool {
    std::fs::read_dir("/lib")
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("ld-musl-"))
        })
}

fn unzip(archive: &Path, dir: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", archive.display()))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        // `enclosed_name` refuses `..` and absolute paths.
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let out = dir.join(name);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut f).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_java_versions() {
        assert_eq!(
            parse_major(r#"openjdk version "25.0.1" 2025-10-21 LTS"#),
            Some(25)
        );
        assert_eq!(parse_major(r#"java version "1.8.0_402""#), Some(8));
        assert_eq!(parse_major(r#"openjdk version "21" 2023-09-19"#), Some(21));
        assert_eq!(parse_major("garbage"), None);
        assert_eq!(
            parse_major(
                "Picked up JAVA_TOOL_OPTIONS: \"-Dfile.encoding=UTF-8\"\nopenjdk version \"25.0.1\" 2025-10-21"
            ),
            Some(25)
        );
    }

    #[test]
    fn asks_adoptium_for_this_systems_jre() {
        let url = adoptium_url(25, "linux", "x86_64").unwrap();
        assert!(
            url.ends_with("/25/hotspot?architecture=x64&image_type=jre&os=linux&vendor=eclipse")
        );
        assert!(
            adoptium_url(25, "macos", "aarch64")
                .unwrap()
                .contains("os=mac")
        );
        assert!(adoptium_url(25, "freebsd", "x86_64").is_none());
        assert!(
            adoptium_url(25, "alpine-linux", "x86_64")
                .unwrap()
                .contains("os=alpine-linux")
        );
        let assets: Vec<Asset> = serde_json::from_str(
            r#"[{"binary":{"package":{"link":"https://x/OpenJDK25U-jre.tar.gz","checksum":"ab","name":"OpenJDK25U-jre.tar.gz"}},"release_name":"jdk-25+36"}]"#,
        )
        .unwrap();
        assert_eq!(assets[0].binary.package.checksum.as_deref(), Some("ab"));
    }

    #[test]
    fn finds_an_unpacked_jre() {
        let dir = tempfile::tempdir().unwrap();
        assert!(find_in(dir.path()).is_none());
        let bin = dir.path().join("jdk-25.0.1+8-jre").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(JAVA_EXE), "").unwrap();
        assert_eq!(find_in(dir.path()), Some(bin.join(JAVA_EXE)));
    }
}
