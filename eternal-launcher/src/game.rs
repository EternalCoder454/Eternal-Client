//! The installed game: its client build, the Minecraft assets it needs, and
//! the staged build an update copies in.
//!
//! `scripts/install.sh` builds the client and stages it, with a
//! `build.json` naming the build, under the launcher folder's `dist`.
//! Installing copies that build to `game` and downloads the assets; a staged
//! build other than the installed one is an update.
//!
//! Eternal: a player's install has nothing staged locally. There the
//! launcher asks the Eterneon server for its newest release ([`Release`]);
//! one the installed build isn't is an update, downloaded into `dist` when
//! the player installs it.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
pub const GAME_BINARY: &str = "eternal-client-game.exe";
#[cfg(not(windows))]
pub const GAME_BINARY: &str = "eternal-client-game";

/// Eternal: the newest release on the server, for a player's install.
pub type Release = Arc<pomme_install::client::Release>;

/// A build id from a published release rather than a local build.
fn is_release_id(id: &str) -> bool {
    id.starts_with("eternal-v") || id.starts_with("nightly-")
}

/// Whether this install takes releases: nothing staged locally by
/// `scripts/install.sh`, only release builds if anything.
pub fn takes_releases() -> bool {
    build_in(&staged_dir()).is_none_or(|b| is_release_id(&b.build))
}

/// Eternal: timeouts as the game's own client has (`eternal-http`): a
/// stalled connection (Wi-Fi dropping, a laptop waking) hung the install's
/// progress or the release check forever. Reads reset the timer, so a slow
/// download still finishes.
fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("eternal-client")
        .connect_timeout(std::time::Duration::from_secs(15))
        .read_timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}

/// The newest release, when this install takes releases.
pub async fn latest_release() -> Result<Option<Release>, String> {
    if !takes_releases() {
        return Ok(None);
    }
    let release =
        pomme_install::client::latest_release(&http()?, pomme_install::client::Channel::Stable)
            .await?;
    Ok(Some(Arc::new(release)))
}

/// The binary's name inside a release zip.
fn zip_binary() -> &'static str {
    pomme_install::client::ZIP_BINARY
}

/// Downloads `release` into `dist`, as `scripts/install.sh` would stage it.
async fn stage_release(
    release: &pomme_install::client::Release,
    progress: &Arc<Mutex<pomme_install::Progress>>,
) -> Result<(), String> {
    let sink = progress.clone();
    let zip = pomme_install::client::download(
        &http()?,
        release,
        pomme_install::client::platform_zip()?,
        &move |p| {
            *sink
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = p
        },
    )
    .await?;
    let temp = root().join("dist.download");
    let _ = std::fs::remove_dir_all(&temp);
    pomme_install::client::extract_flat(&zip, &temp)?;
    let failed = |e: std::io::Error| format!("Couldn't stage the download: {e}");
    pomme_dirs::rename_retrying(&temp.join(zip_binary()), &temp.join(GAME_BINARY))
        .map_err(failed)?;
    let id = release.id();
    let version =
        pomme_install::client::Build::parse(id).map_or_else(|| id.to_owned(), |b| b.to_string());
    let build = Build {
        version,
        build: id.to_owned(),
    };
    std::fs::write(
        temp.join("build.json"),
        serde_json::to_string_pretty(&build).map_err(|e| e.to_string())?,
    )
    .map_err(failed)?;
    let _ = std::fs::remove_dir_all(staged_dir());
    pomme_dirs::rename_retrying(&temp, &staged_dir()).map_err(failed)?;
    Ok(())
}

/// One client build, as `build.json` names it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Build {
    /// The client's crate version.
    pub version: String,
    /// What tells builds apart: the commit and when it was built.
    pub build: String,
}

impl Build {
    pub fn label(&self) -> String {
        format!("{} ({})", self.version, self.build)
    }
}

/// Where the game stands, which the big button acts on.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// A build is staged but not installed, or the assets are missing.
    NotInstalled,
    /// The staged build differs from the installed one.
    UpdateAvailable {
        installed: Build,
        staged: Build,
    },
    Ready(Build),
    /// Nothing installed and nothing staged to install.
    NoBuild,
}

pub fn root() -> PathBuf {
    pomme_dirs::layout().launcher()
}

pub fn installed_dir() -> PathBuf {
    root().join("game")
}

pub fn staged_dir() -> PathBuf {
    root().join("dist")
}

pub fn log_path() -> PathBuf {
    root().join("latest.log")
}

/// The Minecraft version whose assets the client draws with.
pub fn asset_version() -> &'static str {
    pomme_protocol::version::NATIVE.name
}

/// The newest Minecraft version the client joins.
pub fn newest_version() -> &'static str {
    pomme_protocol::version::VERSIONS
        .iter()
        .find(|v| pomme_protocol::version::joinable(v.protocol))
        .map_or(asset_version(), |v| v.name)
}

fn build_in(dir: &Path) -> Option<Build> {
    if !dir.join(GAME_BINARY).is_file() {
        return None;
    }
    serde_json::from_str(&std::fs::read_to_string(dir.join("build.json")).ok()?).ok()
}

fn assets_installed() -> bool {
    let layout = pomme_dirs::layout();
    pomme_install::is_installed(
        &layout.minecraft_assets(),
        &layout.minecraft_versions(),
        asset_version(),
    )
}

pub fn state() -> State {
    state_with(None)
}

/// The state, with the newest release when one is known: a release the
/// installed build isn't counts as staged.
pub fn state_with(release: Option<&Release>) -> State {
    let mut staged = build_in(&staged_dir());
    if let Some(release) = release
        && staged.as_ref().is_none_or(|s| s.build != release.id())
    {
        staged = Some(Build {
            version: pomme_install::client::Build::parse(release.id())
                .map_or_else(|| release.id().to_owned(), |b| b.to_string()),
            build: release.id().to_owned(),
        });
    }
    match (build_in(&installed_dir()), staged) {
        (None, None) => State::NoBuild,
        (None, Some(_)) => State::NotInstalled,
        (Some(_), _) if !assets_installed() => State::NotInstalled,
        (Some(installed), Some(staged)) if installed.build != staged.build => {
            State::UpdateAvailable { installed, staged }
        }
        (Some(installed), _) => State::Ready(installed),
    }
}

/// Copies the staged build in (when there is one) and downloads whatever
/// assets are missing, reporting through `progress`.
pub async fn install(
    progress: Arc<Mutex<pomme_install::Progress>>,
    release: Option<Release>,
) -> Result<(), String> {
    let report = |done, total, status: &str| {
        *progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = pomme_install::Progress {
            done,
            total,
            status: status.into(),
        };
    };
    // Eternal: a release newer than what's installed comes down first.
    if let Some(release) = release
        && build_in(&installed_dir()).is_none_or(|b| b.build != release.id())
        && build_in(&staged_dir()).is_none_or(|b| b.build != release.id())
    {
        report(0, 1, "Downloading Eternal Client…");
        stage_release(&release, &progress).await?;
    }
    if build_in(&staged_dir()).is_some() {
        report(0, 1, "Installing the game…");
        copy_build(&staged_dir(), &installed_dir())
            .map_err(|e| format!("Couldn't install the game: {e}"))?;
    } else if build_in(&installed_dir()).is_none() {
        return Err("No game build to install: run scripts/install.sh first.".into());
    }
    let layout = pomme_dirs::layout();
    let http = http()?;
    let sink = progress.clone();
    pomme_install::install(
        &http,
        &layout.minecraft_assets(),
        &layout.minecraft_versions(),
        asset_version(),
        &move |p| {
            *sink
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = p
        },
    )
    .await
}

/// Puts `from`'s build in `to`. Eternal: every file through a temporary
/// copy and a rename, the one it replaces moved aside first, so a running
/// game keeps what it loaded: copying over its OpenAL or Mesa library
/// truncated it in place on Linux (crashing the game) and failed on
/// Windows, which renames a loaded file but won't overwrite it. What an
/// earlier install moved aside goes first, now that nothing may hold it.
fn copy_build(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(to)?.flatten() {
        if entry.path().extension().is_some_and(|ext| ext == "old") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    // The files a release zip carries beside the binary (the OpenAL
    // library on Linux), then the binary, then what names the build.
    let mut names: Vec<_> = std::fs::read_dir(from)?
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name())
        .filter(|name| name != GAME_BINARY && name != "build.json")
        .collect();
    names.push(GAME_BINARY.into());
    names.push("build.json".into());
    for name in names {
        swap_in(&from.join(&name), &to.join(&name))?;
    }
    Ok(())
}

/// `source` copied to `target` through `<target>.new`, the old `target`
/// renamed to `<target>.old` first.
fn swap_in(source: &Path, target: &Path) -> std::io::Result<()> {
    let with = |suffix: &str| {
        let mut name = target.as_os_str().to_owned();
        name.push(suffix);
        std::path::PathBuf::from(name)
    };
    let (temp, old) = (with(".new"), with(".old"));
    std::fs::copy(source, &temp)?;
    #[cfg(unix)]
    if target.file_name().is_some_and(|n| n == GAME_BINARY) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))?;
    }
    if target.exists() {
        let _ = std::fs::remove_file(&old);
        pomme_dirs::rename_retrying(target, &old)?;
    }
    pomme_dirs::rename_retrying(&temp, target)
}

/// The installed game, with `args`.
fn command(args: &[String]) -> Command {
    let mut command = Command::new(installed_dir().join(GAME_BINARY));
    // The launcher is what updates the game.
    command.arg("--no-update").args(args);
    command
}

/// Starts the installed game with `args`, its output straight in
/// `latest.log`: for when the launcher quits as the game starts.
pub fn launch(args: &[String]) -> std::io::Result<Child> {
    let log = std::fs::File::create(log_path())?;
    command(args)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
}

/// Starts the installed game with `args`, its output read through pipes:
/// into `latest.log`, and to the launcher's log view.
pub fn launch_captured(args: &[String]) -> std::io::Result<crate::capture::Capture> {
    crate::capture::spawn(command(args), &log_path())
}

#[cfg(test)]
mod tests {
    use super::{GAME_BINARY, copy_build};

    #[test]
    fn a_build_replaces_each_file_and_keeps_the_old_aside_once() {
        let root = std::env::temp_dir().join(format!("launcher-copy-{}", std::process::id()));
        let (from, to) = (root.join("staged"), root.join("installed"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        for (name, text) in [
            (GAME_BINARY, "new"),
            ("libopenal.so", "new"),
            ("build.json", "{}"),
        ] {
            std::fs::write(from.join(name), text).unwrap();
        }
        std::fs::write(to.join(GAME_BINARY), "old").unwrap();
        std::fs::write(to.join("libopenal.so"), "old").unwrap();
        copy_build(&from, &to).unwrap();
        let read = |name: &str| std::fs::read_to_string(to.join(name)).unwrap();
        assert_eq!(read(GAME_BINARY), "new");
        assert_eq!(read("libopenal.so"), "new");
        assert_eq!(read("libopenal.so.old"), "old");
        assert!(!to.join("libopenal.so.new").exists());
        // The next install clears what this one moved aside.
        copy_build(&from, &to).unwrap();
        assert_eq!(read("libopenal.so.old"), "new");
        std::fs::remove_file(to.join("libopenal.so.old")).unwrap();
        copy_build(&from, &to).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
