//! Eternal: a singleplayer world on a downloaded server (Fabric, Paper,
//! Pumpkin) in its own process. A worker thread fetches what's missing
//! (the server, then the Java it needs), starts it and hands the port to the
//! connection, which then joins it like any server.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eternal_localserver::process::{LaunchSpec, ServerProcess, Status};
use eternal_localserver::world::WorldServer;
use eternal_localserver::{Cache, ServerKind, catalog, java};

use crate::ui::world_list::{self, WorldSummary};

/// The player the server makes an operator, and whether Mojang vouches for
/// them (online mode).
pub struct LocalPlayer {
    pub name: String,
    pub uuid: uuid::Uuid,
    pub signed_in: bool,
}

#[derive(Default)]
struct Shared {
    /// What the start is doing, for the loading screen.
    status: String,
    error: Option<String>,
    process: Option<ServerProcess>,
    closed: bool,
    /// Left before the start finished: the worker stops what it started.
    closing: bool,
    /// Eternal: set with `closing`; the start's downloads give up on it.
    cancel: Arc<std::sync::atomic::AtomicBool>,
    /// Eternal: where the server listens, for sharing it with friends.
    port: Option<u16>,
}

pub struct LocalWorld {
    dir: PathBuf,
    shared: Arc<Mutex<Shared>>,
}

/// Where downloaded servers and Java are kept, shared by every world.
pub fn cache(game_dir: &Path) -> Cache {
    Cache::new(game_dir.join("local-servers"))
}

impl LocalWorld {
    /// Starts the world's server; the receiver gets its port once it
    /// listens.
    pub fn open(
        summary: &WorldSummary,
        dir: &Path,
        cache: Cache,
        view_distance: u8,
        simulation_distance: u8,
        player: LocalPlayer,
    ) -> (Self, tokio::sync::oneshot::Receiver<Result<u16, String>>) {
        let shared = Arc::new(Mutex::new(Shared {
            status: "Preparing the server...".into(),
            ..Shared::default()
        }));
        let (tx, rx) = tokio::sync::oneshot::channel();
        let spec = Spec {
            server: WorldServer::load(dir),
            dir: dir.to_path_buf(),
            seed: world_list::parse_seed(&summary.seed),
            game_mode: match summary.game_mode {
                world_list::GameMode::Survival => "survival",
                world_list::GameMode::Creative => "creative",
            },
            difficulty: match summary.difficulty {
                world_list::Difficulty::Peaceful => "peaceful",
                world_list::Difficulty::Easy => "easy",
                world_list::Difficulty::Normal => "normal",
                world_list::Difficulty::Hard => "hard",
            },
            hardcore: summary.hardcore,
            superflat: summary.opts.superflat,
            generate_structures: summary.opts.generate_structures,
            allow_commands: summary.allow_commands,
            view_distance,
            simulation_distance,
            player,
        };
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("local-server".into())
            .spawn(move || {
                eternal_localserver::cancel_downloads_with(
                    worker
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .cancel
                        .clone(),
                );
                let result = start(&spec, &cache, &worker);
                let mut s = worker
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                match result {
                    Ok((mut process, _)) if s.closing => {
                        drop(s);
                        process.stop(Duration::from_secs(60));
                        worker
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .closed = true;
                    }
                    Ok((process, port)) => {
                        s.process = Some(process);
                        s.port = Some(port);
                        s.status = "Joining...".into();
                        let _ = tx.send(Ok(port));
                    }
                    Err(error) => {
                        tracing::error!("Local server: {error}");
                        s.error = Some(error.clone());
                        s.closed = true;
                        let _ = tx.send(Err(error));
                    }
                }
            })
            .expect("the local server thread starts");
        (
            Self {
                dir: dir.to_path_buf(),
                shared,
            },
            rx,
        )
    }

    /// The reason the server is gone, if it is.
    pub fn poll(&mut self) -> Result<(), String> {
        let mut s = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(e) = &s.error {
            return Err(e.clone());
        }
        if let Some(p) = &mut s.process
            && let Status::Exited(why) = p.poll()
        {
            s.closed = true;
            s.process = None;
            return Err(why);
        }
        Ok(())
    }

    /// What the start is doing.
    pub fn status(&self) -> String {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .status
            .clone()
    }

    /// Saves and stops in the background.
    pub fn begin_close(&self) {
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            let process = {
                let mut s = shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                s.closing = true;
                s.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                s.process.take()
            };
            match process {
                Some(mut p) => {
                    p.stop(Duration::from_secs(60));
                    shared
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .closed = true;
                }
                // Still starting: nothing is saved yet, and the worker stops
                // the server itself if it comes up after all.
                None => {
                    shared
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .closed = true
                }
            }
        });
    }

    pub fn is_closed(&self) -> bool {
        let s = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        s.closed || (s.process.is_none() && s.error.is_some())
    }

    /// Runs a server console command (`/` commands go through chat).
    pub fn console(&self, line: &str) {
        if let Some(p) = &mut self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .process
        {
            p.command(line);
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The loopback port the server listens on, once it does.
    pub fn port(&self) -> Option<u16> {
        let s = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        s.process.as_ref().and(s.port)
    }
}

struct Spec {
    server: WorldServer,
    dir: PathBuf,
    seed: Option<i64>,
    game_mode: &'static str,
    difficulty: &'static str,
    hardcore: bool,
    superflat: bool,
    generate_structures: bool,
    allow_commands: bool,
    view_distance: u8,
    simulation_distance: u8,
    player: LocalPlayer,
}

fn set_status(shared: &Mutex<Shared>, text: String) {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .status = text;
}

fn megabytes(done: u64, total: Option<u64>) -> String {
    match total {
        Some(t) => format!("{:.1} / {:.1} MB", done as f64 / 1e6, t as f64 / 1e6),
        None => format!("{:.1} MB", done as f64 / 1e6),
    }
}

fn start(
    spec: &Spec,
    cache: &Cache,
    shared: &Mutex<Shared>,
) -> Result<(ServerProcess, u16), String> {
    let kind = spec.server.kind;
    let version = &spec.server.version;
    // The server, once per version.
    let folder = cache.server_dir(kind, version);
    let server_file = match std::fs::read_dir(&folder).ok().and_then(|mut d| {
        d.find_map(|e| {
            e.ok()
                .map(|e| e.path())
                .filter(|p| p.extension().is_none_or(|x| x != "part"))
        })
    }) {
        Some(file) => file,
        None => {
            set_status(shared, format!("Finding the {kind} {version} server..."));
            let artifact = catalog::artifact(kind, version)?;
            let path = folder.join(&artifact.file_name);
            eternal_localserver::download(
                &artifact.url,
                &path,
                artifact.sha.as_deref(),
                &mut |d, t| {
                    set_status(
                        shared,
                        format!(
                            "Downloading the {kind} {version} server: {}",
                            megabytes(d, t)
                        ),
                    );
                },
            )?;
            path
        }
    };
    // Its Java.
    let java = if kind.needs_java() {
        set_status(shared, "Finding Java...".into());
        let major = java::required_major_cached(cache, version);
        Some(java::find_or_download(cache, major, &mut |d, t| {
            set_status(
                shared,
                format!("Downloading Java {major}: {}", megabytes(d, t)),
            );
        })?)
    } else {
        None
    };
    // Eternal: a Fabric world gets its default mods (and a later default
    // when the list grows).
    if !eternal_localserver::addons::pending_defaults(&spec.server).is_empty() {
        set_status(shared, "Installing server mods...".into());
        let mut server = WorldServer::load(&spec.dir);
        let progress = Arc::new(eternal_modrinth::install::Progress::default());
        for failure in
            eternal_localserver::addons::install_defaults(&mut server, &spec.dir, &progress)
        {
            tracing::warn!("Default server add-on not installed: {failure}");
        }
        if let Err(e) = server.save(&spec.dir) {
            tracing::warn!("Couldn't save the world's server settings: {e}");
        }
    }
    set_status(shared, format!("Starting {kind} {version}..."));
    let mut process = ServerProcess::start(&LaunchSpec {
        kind,
        java,
        java_args: spec.server.java_arg_list(),
        server_file,
        world_dir: spec.dir.clone(),
        seed: spec.seed,
        game_mode: spec.game_mode.into(),
        difficulty: spec.difficulty.into(),
        hardcore: spec.hardcore,
        superflat: spec.superflat,
        generate_structures: spec.generate_structures,
        view_distance: spec.view_distance,
        simulation_distance: spec.simulation_distance,
        online_mode: spec.player.signed_in,
        player: Some((
            spec.player.name.clone(),
            spec.player.uuid.hyphenated().to_string(),
        )),
        allow_commands: spec.allow_commands,
    })?;
    // A first start downloads the game and its libraries: give it time.
    let deadline = std::time::Instant::now() + Duration::from_secs(15 * 60);
    loop {
        match process.poll() {
            Status::Ready(port) => return Ok((process, port)),
            Status::Exited(why) => return Err(why),
            Status::Starting(line) if !line.is_empty() => {
                set_status(shared, format!("{kind}: {line}"))
            }
            Status::Starting(_) => {}
        }
        if shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .closing
        {
            process.stop(Duration::from_secs(30));
            return Err("Left before the server started".into());
        }
        if std::time::Instant::now() > deadline {
            process.stop(Duration::from_secs(5));
            return Err("The server took too long to start".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Whether `dir` runs on a downloaded server rather than SteelMC.
pub fn is_local_server(dir: &Path) -> bool {
    WorldServer::load(dir).kind != ServerKind::Steel
}
