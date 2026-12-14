//! The installed game: its client build, the Minecraft assets it needs, and
//! the staged build an update copies in.
//!
//! `scripts/install.sh` builds the client and stages it, with a
//! `build.json` naming the build, under the launcher folder's `dist`.
//! Installing copies that build to `game` and downloads the assets; a staged
//! build other than the installed one is an update.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

pub const GAME_BINARY: &str = "eternal-client-game";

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
    match (build_in(&installed_dir()), build_in(&staged_dir())) {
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
pub async fn install(progress: Arc<Mutex<pomme_install::Progress>>) -> Result<(), String> {
    let report = |done, total, status: &str| {
        *progress.lock().unwrap() = pomme_install::Progress {
            done,
            total,
            status: status.into(),
        };
    };
    if build_in(&staged_dir()).is_some() {
        report(0, 1, "Installing the game…");
        copy_build(&staged_dir(), &installed_dir())
            .map_err(|e| format!("Couldn't install the game: {e}"))?;
    } else if build_in(&installed_dir()).is_none() {
        return Err("No game build to install: run scripts/install.sh first.".into());
    }
    let layout = pomme_dirs::layout();
    let http = reqwest::Client::builder()
        .user_agent("eternal-client")
        .build()
        .map_err(|e| e.to_string())?;
    let sink = progress.clone();
    pomme_install::install(
        &http,
        &layout.minecraft_assets(),
        &layout.minecraft_versions(),
        asset_version(),
        &move |p| *sink.lock().unwrap() = p,
    )
    .await
}

/// Puts `from`'s build in `to`, the binary through a temporary file so a
/// running game keeps its own.
fn copy_build(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    let temp = to.join(format!("{GAME_BINARY}.new"));
    std::fs::copy(from.join(GAME_BINARY), &temp)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&temp, to.join(GAME_BINARY))?;
    std::fs::copy(from.join("build.json"), to.join("build.json"))?;
    Ok(())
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
