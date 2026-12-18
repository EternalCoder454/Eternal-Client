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
    /// Eternal: how far a download with a known size is, 0 to 1.
    progress: Option<f32>,
    error: Option<String>,
    process: Option<ServerProcess>,
    closed: bool,
    /// Left before the start finished: the worker stops what it started.
    closing: bool,
    /// Eternal: set with `closing`; the start's downloads give up on it.
    cancel: Arc<std::sync::atomic::AtomicBool>,
    /// Eternal: where the server listens, for sharing it with friends.
    port: Option<u16>,
    /// Eternal: server mods taken out because they stopped the start, for
    /// a toast.
    notice: Option<String>,
    /// Eternal: console commands for when the player is in the world.
    join_commands: Vec<String>,
}

pub struct LocalWorld {
    dir: PathBuf,
    shared: Arc<Mutex<Shared>>,
}

/// Where downloaded servers and Java are kept, shared by every world.
/// Eternal: worlds whose picked add-ons are still installing (Create World
/// starts them in the background); a start waits for them, so the mods are
/// there and the world's add-on list has one writer at a time.
static INSTALLING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn same_dir(a: &Path, b: &Path) -> bool {
    a == b || std::fs::canonicalize(a).ok() == std::fs::canonicalize(b).ok()
}

/// Marks `dir` as installing add-ons until the returned guard drops.
pub fn installing(dir: &Path) -> InstallingGuard {
    INSTALLING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(dir.to_path_buf());
    InstallingGuard(dir.to_path_buf())
}

pub struct InstallingGuard(PathBuf);

impl Drop for InstallingGuard {
    fn drop(&mut self) {
        let mut list = INSTALLING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(i) = list.iter().position(|d| *d == self.0) {
            list.swap_remove(i);
        }
    }
}

fn still_installing(dir: &Path) -> bool {
    INSTALLING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|d| same_dir(d, dir))
}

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
            level_type: summary.opts.world_type().level_type(),
            bonus_chest: summary.opts.bonus_chest,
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
                        // Eternal: players see the cause in plain words.
                        let error = eternal_localserver::plain_error(&error);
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
    /// Eternal: the server mods taken out to start this world, once.
    pub fn take_notice(&self) -> Option<String> {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .notice
            .take()
    }

    /// Eternal: the player is in the world: runs what waited for that.
    pub fn on_joined(&self) {
        let mut s = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let commands = std::mem::take(&mut s.join_commands);
        if let Some(p) = &mut s.process {
            for line in commands {
                p.command(&line);
            }
        }
    }

    /// Eternal: how far the current download is, when its size is known.
    pub fn progress(&self) -> Option<f32> {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .progress
    }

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
    level_type: &'static str,
    /// Placed at spawn on the world's first start (vanilla's dedicated
    /// server has no setting for it).
    bonus_chest: bool,
    generate_structures: bool,
    allow_commands: bool,
    view_distance: u8,
    simulation_distance: u8,
    player: LocalPlayer,
}

/// Whether Mojang's session server takes a connection within a few
/// seconds; on its own thread so a resolver that hangs can't hold the start.
fn session_server_reachable() -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("Session check".into())
        .spawn(move || {
            use std::net::ToSocketAddrs;
            let reached = ("sessionserver.mojang.com", 443)
                .to_socket_addrs()
                .is_ok_and(|mut addrs| {
                    addrs.by_ref().take(2).any(|a| {
                        std::net::TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok()
                    })
                });
            let _ = tx.send(reached);
        });
    // A thread that can't start: assume online, as before.
    spawned.is_err() || rx.recv_timeout(Duration::from_secs(8)).unwrap_or(false)
}

/// The per-player files of a 26.x world: inventory, statistics and
/// advancements.
const PLAYER_FILES: [(&str, &str); 3] = [
    ("players/data", "dat"),
    ("players/stats", "json"),
    ("players/advancements", "json"),
];

/// Written while a world runs offline: whose files were moved where.
const OFFLINE_MARK: &str = "players/eternal-offline-session.json";

/// Copies the player's files to their offline profile, the offline ones
/// kept as `.before-offline`.
fn use_offline_profile(world: &Path, real: uuid::Uuid, offline: uuid::Uuid) {
    for (dir, ext) in PLAYER_FILES {
        let folder = world.join(dir);
        let from = folder.join(format!("{real}.{ext}"));
        let to = folder.join(format!("{offline}.{ext}"));
        if !from.is_file() {
            continue;
        }
        if to.is_file() {
            let _ = std::fs::rename(&to, folder.join(format!("{offline}.{ext}.before-offline")));
        }
        if let Err(e) = std::fs::copy(&from, &to) {
            tracing::warn!("Couldn't copy {} for offline play: {e}", from.display());
        }
    }
    let mark = serde_json::json!({ "real": real, "offline": offline });
    if let Err(e) = std::fs::create_dir_all(world.join("players"))
        .and_then(|()| std::fs::write(world.join(OFFLINE_MARK), mark.to_string()))
    {
        tracing::warn!("Couldn't note the offline session: {e}");
    }
}

/// After an offline session: what was played offline goes back to the
/// signed-in profile, the old files kept as `.before-online`.
fn restore_online_profile(world: &Path) {
    let mark_path = world.join(OFFLINE_MARK);
    let Ok(text) = std::fs::read_to_string(&mark_path) else {
        return;
    };
    let parse = |key: &str| {
        serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get(key)?.as_str()?.parse::<uuid::Uuid>().ok())
    };
    let (Some(real), Some(offline)) = (parse("real"), parse("offline")) else {
        let _ = std::fs::remove_file(&mark_path);
        return;
    };
    for (dir, ext) in PLAYER_FILES {
        let folder = world.join(dir);
        let from = folder.join(format!("{offline}.{ext}"));
        let to = folder.join(format!("{real}.{ext}"));
        if !from.is_file() {
            continue;
        }
        if to.is_file() {
            let _ = std::fs::rename(&to, folder.join(format!("{real}.{ext}.before-online")));
        }
        if let Err(e) = std::fs::copy(&from, &to) {
            tracing::warn!(
                "Couldn't bring back {} from offline play: {e}",
                to.display()
            );
            return;
        }
    }
    let _ = std::fs::remove_file(&mark_path);
}

fn set_status(shared: &Mutex<Shared>, text: String) {
    let mut s = shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    s.status = text;
    s.progress = None;
}

/// A download's status line and its share done.
fn set_download(shared: &Mutex<Shared>, text: String, done: u64, total: Option<u64>) {
    let mut s = shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    s.status = text;
    s.progress = total
        .filter(|t| *t > 0)
        .map(|t| (done as f64 / t as f64).clamp(0.0, 1.0) as f32);
}

/// A server's start-up line as the loading screen says it, with how far
/// spawn preparation is when the line gives it.
fn starting_text(line: &str) -> (String, Option<f32>) {
    // Vanilla `menu.preparingSpawn`.
    if let Some(rest) = line.split("Preparing spawn area: ").nth(1) {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(percent) = digits.parse::<u32>() {
            let percent = percent.min(100);
            return (
                format!("Preparing spawn area: {percent}%"),
                Some(percent as f32 / 100.0),
            );
        }
    }
    let text = if line.starts_with("Preparing") || line.starts_with("Generating") {
        "Preparing the world..."
    } else if line.starts_with("Downloading") {
        "Downloading server files..."
    } else if line.starts_with("Loading") || line.starts_with("Applying") {
        "Loading the server..."
    } else if line.starts_with("Done") {
        "Joining world..."
    } else {
        "Starting the server..."
    };
    (text.to_owned(), None)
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
                    set_download(
                        shared,
                        format!(
                            "Downloading the {kind} {version} server: {}",
                            megabytes(d, t)
                        ),
                        d,
                        t,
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
            set_download(
                shared,
                format!("Downloading Java {major}: {}", megabytes(d, t)),
                d,
                t,
            );
        })?)
    } else {
        None
    };
    // Eternal: the add-ons picked in Create World first.
    if still_installing(&spec.dir) {
        set_status(shared, "Installing server mods...".into());
        while still_installing(&spec.dir) {
            if shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .closing
            {
                return Err("Left before the server started".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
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
    // Eternal: a signed-in player with no way to Mojang (a laptop on a
    // train) couldn't open their own world: the server's sign-in check
    // fails. Vanilla's integrated server skips the check for its owner;
    // here the server runs offline and the player's files move to the
    // offline profile, and back at the next online start.
    let vanilla_files = matches!(kind, ServerKind::Fabric | ServerKind::Paper);
    let mut online = spec.player.signed_in;
    let mut player_uuid = spec.player.uuid;
    if online {
        set_status(shared, "Checking Mojang's sign-in servers...".into());
        if !session_server_reachable() {
            tracing::warn!("Mojang's session server is unreachable; opening the world offline");
            set_status(shared, "Mojang can't be reached: opening offline".into());
            online = false;
            player_uuid = eternal_game::user::UserData::offline_uuid(&spec.player.name);
            if vanilla_files {
                use_offline_profile(&spec.dir, spec.player.uuid, player_uuid);
            }
        } else if vanilla_files {
            restore_online_profile(&spec.dir);
        }
    }
    set_status(shared, format!("Starting {kind} {version}..."));
    let launch = LaunchSpec {
        kind,
        java,
        java_args: spec.server.java_arg_list(),
        server_file,
        world_dir: spec.dir.clone(),
        seed: spec.seed,
        game_mode: spec.game_mode.into(),
        difficulty: spec.difficulty.into(),
        hardcore: spec.hardcore,
        level_type: spec.level_type.into(),
        generate_structures: spec.generate_structures,
        view_distance: spec.view_distance,
        simulation_distance: spec.simulation_distance,
        online_mode: online,
        player: Some((
            spec.player.name.clone(),
            player_uuid.hyphenated().to_string(),
        )),
        allow_commands: spec.allow_commands,
    };
    let mut retried = false;
    // No level.dat yet: the server makes the world on this start.
    let first_start = !spec.dir.join("level.dat").exists();
    let mut process = ServerProcess::start(&launch)?;
    // A first start downloads the game and its libraries: give it time.
    let mut deadline = std::time::Instant::now() + Duration::from_secs(15 * 60);
    loop {
        match process.poll() {
            Status::Ready(port) => {
                // Vanilla `MinecraftServer.setInitialSpawn` places the bonus
                // chest at the world spawn, and the console's commands run
                // from there. A 26.x server keeps no spawn chunks loaded, so
                // it waits for the player to arrive.
                if first_start && spec.bonus_chest && vanilla_files {
                    shared
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .join_commands
                        .push("place feature minecraft:bonus_chest".into());
                }
                // Eternal: Done comes before the server takes players
                // reliably; it is ready once it answers the server list's
                // ping (normally at once; bounded so a server that never
                // answers still gets the join's own error).
                set_status(shared, "Joining world...".into());
                let until = std::time::Instant::now() + Duration::from_secs(20);
                while !eternal_localserver::process::answers_status(port, Duration::from_secs(2))
                    && std::time::Instant::now() < until
                {
                    if shared
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .closing
                    {
                        // Left: the worker stops the server.
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                return Ok((process, port));
            }
            // Eternal: a server mod that breaks the start (built for another
            // version, a failing mixin) is taken out and the world started
            // again, once; the player is told which.
            Status::Exited(why) if !retried && kind == ServerKind::Fabric => {
                retried = true;
                let log = std::fs::read_to_string(
                    eternal_localserver::world::server_dir(&spec.dir)
                        .join("logs")
                        .join("latest.log"),
                )
                .unwrap_or_default();
                let mut server = WorldServer::load(&spec.dir);
                let removed =
                    eternal_localserver::addons::remove_blamed(&mut server, &spec.dir, &log);
                if removed.is_empty() {
                    return Err(why);
                }
                if let Err(e) = server.save(&spec.dir) {
                    tracing::warn!("Couldn't save the world's server settings: {e}");
                }
                tracing::warn!("Server mods that stopped the start were removed: {removed:?}");
                shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .notice = Some(removed.join(", "));
                set_status(
                    shared,
                    format!(
                        "Starting {kind} {version} without {}...",
                        removed.join(", ")
                    ),
                );
                process = ServerProcess::start(&launch)?;
                deadline = std::time::Instant::now() + Duration::from_secs(15 * 60);
                continue;
            }
            Status::Exited(why) => return Err(why),
            Status::Starting(line) if !line.is_empty() => {
                // Eternal: the player sees what the start is at in plain
                // words; the server's own line goes to the log.
                tracing::debug!("{kind}: {line}");
                let (text, progress) = starting_text(&line);
                let mut s = shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                s.status = text;
                s.progress = progress;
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

#[cfg(test)]
mod tests {
    #[test]
    fn starting_lines_are_plain() {
        let (text, p) = super::starting_text("Preparing spawn area: 42%");
        assert_eq!(text, "Preparing spawn area: 42%");
        assert_eq!(p, Some(0.42));
        assert_eq!(
            super::starting_text("Loading 12 mods:").0,
            "Loading the server..."
        );
        assert_eq!(
            super::starting_text("Starting minecraft server version 26.4").0,
            "Starting the server..."
        );
    }

    use super::*;

    #[test]
    fn offline_play_moves_the_players_files_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let world = dir.path();
        let real = uuid::Uuid::from_u128(1);
        let offline = uuid::Uuid::from_u128(2);
        let data = world.join("players/data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join(format!("{real}.dat")), "online inventory").unwrap();
        std::fs::write(data.join(format!("{offline}.dat")), "old offline").unwrap();

        use_offline_profile(world, real, offline);
        assert_eq!(
            std::fs::read_to_string(data.join(format!("{offline}.dat"))).unwrap(),
            "online inventory"
        );
        assert!(data.join(format!("{offline}.dat.before-offline")).is_file());
        assert!(world.join(OFFLINE_MARK).is_file());

        // Played offline: the offline file changed.
        std::fs::write(data.join(format!("{offline}.dat")), "after offline play").unwrap();
        restore_online_profile(world);
        assert_eq!(
            std::fs::read_to_string(data.join(format!("{real}.dat"))).unwrap(),
            "after offline play"
        );
        assert_eq!(
            std::fs::read_to_string(data.join(format!("{real}.dat.before-online"))).unwrap(),
            "online inventory"
        );
        assert!(!world.join(OFFLINE_MARK).exists());
        // Nothing to bring back without the mark.
        std::fs::write(data.join(format!("{offline}.dat")), "stray").unwrap();
        restore_online_profile(world);
        assert_eq!(
            std::fs::read_to_string(data.join(format!("{real}.dat"))).unwrap(),
            "after offline play"
        );
    }
}
