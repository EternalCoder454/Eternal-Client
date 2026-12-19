//! Starting a world's downloaded server, knowing when it's ready, and
//! stopping it cleanly.
//!
//! The server runs in `<world>/.server/` and keeps the world itself in the
//! save folder (`--universe <saves> --world <name>` for Java servers), so a
//! world switched between servers keeps its save.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::ServerKind;
use crate::properties::Properties;

/// What a start needs.
#[derive(Clone)]
pub struct LaunchSpec {
    pub kind: ServerKind,
    /// The Java to run (Fabric, Paper).
    pub java: Option<PathBuf>,
    pub java_args: Vec<String>,
    /// The cached server (jar or Pumpkin binary).
    pub server_file: PathBuf,
    pub world_dir: PathBuf,
    pub seed: Option<i64>,
    /// `survival`, `creative`, ...
    pub game_mode: String,
    /// `peaceful`, `easy`, ...
    pub difficulty: String,
    pub hardcore: bool,
    /// `level-type`: vanilla `minecraft:normal`, `minecraft:flat`,
    /// `minecraft:large_biomes` or `minecraft:amplified`.
    pub level_type: String,
    pub generate_structures: bool,
    pub view_distance: u8,
    pub simulation_distance: u8,
    /// Whether players are checked with Mojang (needs a signed-in account).
    pub online_mode: bool,
    /// Made an operator when commands are allowed.
    pub player: Option<(String, String)>,
    pub allow_commands: bool,
}

/// Where a start is up to.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Still loading; the latest line it printed.
    Starting(String),
    /// Listening on `port`.
    Ready(u16),
    /// It stopped; its last lines.
    Exited(String),
}

pub struct ServerProcess {
    child: Child,
    stdin: Option<ChildStdin>,
    pub port: u16,
    log: Arc<Mutex<VecDeque<String>>>,
    ready: bool,
    /// Eternal: a vanilla-based server (Fabric, Paper) printed its `Done
    /// (...)!` line. It listens before its spawn is prepared, and a login
    /// then is closed at once, so its port alone isn't ready.
    done: Arc<AtomicBool>,
    wait_for_done: bool,
    /// Eternal: its `.server` folder, where the pid file is.
    dir: PathBuf,
    /// Eternal: output readers still running.
    reading: Arc<std::sync::atomic::AtomicUsize>,
}

/// Lines of the server's output kept for errors and the progress line.
const LOG_LINES: usize = 200;

impl ServerProcess {
    pub fn start(spec: &LaunchSpec) -> Result<Self, String> {
        // The server runs in the world's `.server` folder, so every path it
        // gets must not depend on the client's working directory.
        let world_dir = std::path::absolute(&spec.world_dir)
            .map_err(|e| format!("{}: {e}", spec.world_dir.display()))?;
        // Eternal: the server is handed its world as `../..` from its
        // folder plus the world's name. A symlinked world (or saves folder)
        // made `..` leave through the link's target, where the name means
        // nothing, so the server made a fresh world there. The real path
        // keeps both halves on the same side. Windows resolves `..` by the
        // path's text, so a junction there needs nothing.
        #[cfg(unix)]
        let world_dir = world_dir.canonicalize().unwrap_or(world_dir);
        let spec = &LaunchSpec {
            world_dir,
            server_file: std::path::absolute(&spec.server_file).unwrap_or(spec.server_file.clone()),
            // Eternal: a bare `java` (found on PATH) stays bare; made
            // absolute it named `<client folder>/java`, which doesn't exist.
            java: spec.java.as_ref().map(|j| {
                if j.parent().is_some_and(|p| !p.as_os_str().is_empty()) {
                    std::path::absolute(j).unwrap_or(j.clone())
                } else {
                    j.clone()
                }
            }),
            ..spec.clone()
        };
        let dir = crate::world::server_dir(&spec.world_dir);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        stop_stale(&dir);
        let port = free_port()?;
        prepare(&dir, spec, port)?;
        let mut cmd = command(spec, &dir)?;
        cmd.current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = spawn_tied(cmd).map_err(|e| format!("Could not start the server: {e}"))?;
        // Eternal: a server the game can't stop (it crashed or was killed)
        // closes with it on Windows, and is found by the next start
        // elsewhere; it held the world's session.lock and gigabytes of
        // memory.
        close_with_the_game(&child);
        let _ = std::fs::write(dir.join(PID_FILE), child.id().to_string());
        let log = Arc::new(Mutex::new(VecDeque::new()));
        let done = Arc::new(AtomicBool::new(false));
        let reading = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        for out in [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let log = log.clone();
            let done = done.clone();
            let reading = reading.clone();
            reading.fetch_add(1, Ordering::AcqRel);
            std::thread::Builder::new()
                .name("local-server-log".into())
                .spawn(move || {
                    // Bytes, read leniently: a JVM on Windows writes in the
                    // system code page, and `lines()` stopped at the first
                    // line that wasn't UTF-8, so the pipe filled, the server
                    // blocked, and its "Done" never arrived.
                    let mut out = BufReader::new(out);
                    let mut bytes = Vec::new();
                    loop {
                        bytes.clear();
                        match out.read_until(b'\n', &mut bytes) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {}
                        }
                        let line = String::from_utf8_lossy(&bytes);
                        let line = line.trim_end_matches(['\n', '\r']).to_owned();
                        tracing::info!(target: "local_server", "{line}");
                        if is_done_line(&line) {
                            done.store(true, Ordering::Relaxed);
                        }
                        let mut log = log
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if log.len() == LOG_LINES {
                            log.pop_front();
                        }
                        log.push_back(line);
                    }
                    reading.fetch_sub(1, Ordering::AcqRel);
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            stdin: child.stdin.take(),
            child,
            port,
            log,
            ready: false,
            done,
            wait_for_done: matches!(spec.kind, ServerKind::Fabric | ServerKind::Paper),
            dir,
            reading,
        })
    }

    /// Checks on the start without blocking.
    pub fn poll(&mut self) -> Status {
        if let Ok(Some(status)) = self.child.try_wait() {
            // Eternal: the readers may still hold the last lines (the
            // reason); waited for briefly, or the message came up empty.
            let deadline = std::time::Instant::now() + Duration::from_millis(500);
            while self.reading.load(Ordering::Acquire) > 0 && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            let log = self
                .log
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            return Status::Exited(exit_message(
                &status.to_string(),
                &log.iter().cloned().collect::<Vec<_>>(),
                &self.dir,
            ));
        }
        if !self.ready && (!self.wait_for_done || self.done.load(Ordering::Relaxed)) {
            let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
            self.ready = TcpStream::connect_timeout(&addr, Duration::from_millis(50)).is_ok();
        }
        if self.ready {
            Status::Ready(self.port)
        } else {
            let log = self
                .log
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Status::Starting(
                log.iter()
                    .rev()
                    .find_map(|l| progress_line(l))
                    .unwrap_or_default(),
            )
        }
    }

    /// Runs a console command (`say hi`, `op name`).
    pub fn command(&mut self, line: &str) {
        if let Some(stdin) = &mut self.stdin {
            let _ = writeln!(stdin, "{line}");
            let _ = stdin.flush();
        }
    }

    /// Saves and stops, waiting up to `grace` before killing it.
    pub fn stop(&mut self, grace: Duration) {
        self.command("stop");
        let deadline = std::time::Instant::now() + grace;
        while std::time::Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ServerProcess {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            self.stop(Duration::from_secs(20));
        }
        let _ = std::fs::remove_file(self.dir.join(PID_FILE));
    }
}

/// Eternal: the running server's process id, in its `.server` folder.
const PID_FILE: &str = "server.pid";

/// Eternal: a server this world's folder still runs from an earlier game
/// that crashed or was killed: asked to stop (a Java server saves on
/// SIGTERM) and waited for, so this start doesn't fail on the world's
/// session.lock. Only a process whose working directory is this folder
/// is touched, so a reused process id is left alone.
#[cfg(target_os = "linux")]
fn stop_stale(dir: &Path) {
    let Some(pid) = std::fs::read_to_string(dir.join(PID_FILE))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
    else {
        return;
    };
    let proc = PathBuf::from(format!("/proc/{pid}"));
    let ours = std::fs::read_link(proc.join("cwd"))
        .ok()
        .zip(std::fs::canonicalize(dir).ok())
        .is_some_and(|(cwd, dir)| cwd == dir);
    if !ours {
        let _ = std::fs::remove_file(dir.join(PID_FILE));
        return;
    }
    tracing::warn!(
        "A server from an earlier session still runs this world (pid {pid}); stopping it"
    );
    let _ = Command::new("kill").arg(pid.to_string()).status();
    // A zombie has exited (only its parent hasn't collected it yet).
    let running = || {
        std::fs::read_to_string(proc.join("stat")).is_ok_and(|stat| {
            stat.rsplit_once(')')
                .and_then(|(_, rest)| rest.trim_start().chars().next())
                .is_some_and(|state| !matches!(state, 'Z' | 'X'))
        })
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while running() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    if running() {
        let _ = Command::new("kill").arg("-9").arg(pid.to_string()).status();
        std::thread::sleep(Duration::from_millis(500));
    }
    let _ = std::fs::remove_file(dir.join(PID_FILE));
}

#[cfg(not(target_os = "linux"))]
fn stop_stale(_dir: &Path) {}

/// Eternal: on Windows the server joins a job that ends when the game's
/// last handle to it closes, which the system does when the game exits
/// in any way.
#[cfg(windows)]
fn close_with_the_game(child: &Child) {
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let job = *JOB.get_or_init(|| {
        // SAFETY: plain Win32 calls on a handle made here and kept for the
        // game's life (never closed: closing ends the servers).
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return 0;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            job as usize
        }
    });
    if job != 0 {
        // SAFETY: the child's handle is open while `child` lives.
        unsafe {
            AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
        }
    }
}

#[cfg(not(windows))]
fn close_with_the_game(_child: &Child) {}

/// A free local port.
fn free_port() -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| e.to_string())
}

/// Vanilla `DedicatedServer.initServer`'s last line, `Done (1.234s)! For
/// help, type "help"`, behind the log's `[time] [thread/INFO]: ` prefix.
fn is_done_line(line: &str) -> bool {
    line.split_once("]: ")
        .map_or(line, |(_, message)| message)
        .starts_with("Done (")
        && line.contains("For help")
}

/// Eternal: whether the server on `port` answers a status request (the
/// server list's ping). A vanilla server prints Done before its first tick
/// builds the status, and until then closes status requests; under load,
/// joins made in that window were closed too. Ready means answering.
pub fn answers_status(port: u16, timeout: Duration) -> bool {
    fn varint(out: &mut Vec<u8>, mut v: u32) {
        loop {
            let byte = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                out.push(byte);
                return;
            }
            out.push(byte | 0x80);
        }
    }
    fn read_varint(r: &mut impl std::io::Read) -> std::io::Result<u32> {
        let mut value = 0u32;
        for i in 0..5 {
            let mut b = [0u8; 1];
            r.read_exact(&mut b)?;
            value |= u32::from(b[0] & 0x7F) << (7 * i);
            if b[0] & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(std::io::ErrorKind::InvalidData.into())
    }
    let ping = || -> std::io::Result<bool> {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        // Handshake: id 0, any protocol (status answers every version),
        // host, port, next state 1 (status). Then the status request.
        let mut body = vec![0x00];
        varint(&mut body, 0);
        varint(&mut body, 9);
        body.extend_from_slice(b"127.0.0.1");
        body.extend_from_slice(&port.to_be_bytes());
        body.push(0x01);
        let mut packet = Vec::new();
        varint(&mut packet, body.len() as u32);
        packet.extend_from_slice(&body);
        packet.extend_from_slice(&[0x01, 0x00]);
        stream.write_all(&packet)?;
        let len = read_varint(&mut stream)?;
        let id = read_varint(&mut stream)?;
        Ok(len > 1 && id == 0x00)
    };
    ping().unwrap_or(false)
}

/// The useful part of a progress line (`Preparing spawn area: 42%`).
fn progress_line(line: &str) -> Option<String> {
    let text = line.rsplit("]: ").next().unwrap_or(line).trim();
    let wanted = [
        "Preparing",
        "Loading",
        "Downloading",
        "Starting",
        "Done",
        "Generating",
        "Applying",
    ];
    wanted
        .iter()
        .any(|w| text.starts_with(w))
        .then(|| text.chars().take(80).collect())
}

fn command(spec: &LaunchSpec, dir: &Path) -> Result<Command, String> {
    let universe = spec
        .world_dir
        .parent()
        .ok_or("The world has no parent folder")?;
    let name = spec
        .world_dir
        .file_name()
        .ok_or("The world folder has no name")?
        .to_string_lossy()
        .into_owned();
    match spec.kind {
        ServerKind::Fabric | ServerKind::Paper => {
            let java = spec.java.as_ref().ok_or("No Java to run the server with")?;
            let jar = dir.join("server.jar");
            link_or_copy(&spec.server_file, &jar)?;
            // Eternal: relative to the server's folder, its working
            // directory: java.exe reads its arguments in the system's code
            // page, so a Windows user name outside it (Ł on a Western one,
            // any CJK on English) made the absolute paths unreadable
            // ("Unable to access jarfile").
            let universe: &Path = if dir == crate::world::server_dir(&spec.world_dir) {
                Path::new("../..")
            } else {
                universe
            };
            let mut cmd = Command::new(java);
            // Eternal: user-wide Java options (the old "fix Minecraft
            // memory" advice sets `_JAVA_OPTIONS=-Xmx512M`) override the
            // memory chosen here; the server runs out or never starts.
            for var in ["_JAVA_OPTIONS", "JDK_JAVA_OPTIONS"] {
                if let Some(value) = std::env::var_os(var) {
                    tracing::info!("Not passing {var}={value:?} to the world's server");
                    cmd.env_remove(var);
                }
            }
            cmd.args(fit_memory(&spec.java_args, total_memory_mb()))
                .arg("-jar")
                .arg("server.jar")
                .arg("--nogui");
            // Eternal: a world name outside ASCII goes only through
            // `level-name` in server.properties (escaped there), for the same
            // code page reason: an emoji or a Cyrillic name reached Java as
            // `?`, which Windows refuses in a path.
            let world_arg = name.is_ascii().then_some(&name);
            match spec.kind {
                ServerKind::Paper => {
                    cmd.arg("--world-container").arg(universe);
                    if let Some(name) = world_arg {
                        cmd.arg("--level-name").arg(name);
                    }
                }
                _ => {
                    cmd.arg("--universe").arg(universe);
                    if let Some(name) = world_arg {
                        cmd.arg("--world").arg(name);
                    }
                }
            }
            Ok(cmd)
        }
        ServerKind::Pumpkin => {
            let exe = dir.join(spec.server_file.file_name().unwrap_or_default());
            link_or_copy(&spec.server_file, &exe)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755));
            }
            Ok(Command::new(exe))
        }
        ServerKind::Steel => Err("SteelMC runs inside the client".to_owned()),
    }
}

fn link_or_copy(from: &Path, to: &Path) -> Result<(), String> {
    if to.is_file()
        && std::fs::metadata(from).ok().map(|m| m.len())
            == std::fs::metadata(to).ok().map(|m| m.len())
    {
        return Ok(());
    }
    let _ = std::fs::remove_file(to);
    std::fs::hard_link(from, to)
        .or_else(|_| std::fs::copy(from, to).map(|_| ()))
        .map_err(|e| format!("{}: {e}", to.display()))
}

/// Eternal: `text` as Java's `Properties.load` reads it back whatever the
/// file's encoding: non-ASCII as `\uXXXX` (UTF-16 units), backslashes
/// doubled.
fn properties_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            c if c.is_ascii() => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out
}

/// Writes the files a first start would otherwise stop on (`eula.txt`) and
/// the settings this world runs with.
fn prepare(dir: &Path, spec: &LaunchSpec, port: u16) -> Result<(), String> {
    let write = |name: &str, text: &str| write_replacing(&dir.join(name), text);
    // The player accepted Mojang's EULA with the game.
    write("eula.txt", "eula=true\n")?;
    match spec.kind {
        ServerKind::Fabric | ServerKind::Paper => {
            let path = dir.join("server.properties");
            let mut p = Properties::parse(&read_kept(&path)?);
            apply_properties(&mut p, spec, port);
            if let Some(name) = spec.world_dir.file_name() {
                p.set("level-name", &properties_escape(&name.to_string_lossy()));
            }
            write("server.properties", &p.to_text())?;
            if let Some((name, uuid)) = spec.player.as_ref().filter(|_| spec.allow_commands) {
                write("ops.json", &ops_json(name, uuid))?;
            }
            // Eternal: `/mods` on Fabric, vanilla-safe settings on Paper.
            match spec.kind {
                ServerKind::Fabric => crate::tuning::write_mods_command(dir)?,
                _ => crate::tuning::tune_paper(dir),
            }
            Ok(())
        }
        ServerKind::Pumpkin => {
            std::fs::create_dir_all(dir.join("config")).map_err(|e| e.to_string())?;
            let path = dir.join("config").join("configuration.toml");
            let text = read_kept(&path)?;
            let text = set_toml(&text, "server_address", &format!("\"127.0.0.1:{port}\""));
            let text = set_toml(&text, "online_mode", &spec.online_mode.to_string());
            let text = set_toml(&text, "view_distance", &spec.view_distance.to_string());
            let text = set_toml(
                &text,
                "simulation_distance",
                &spec.simulation_distance.to_string(),
            );
            write_replacing(&path, &text)
        }
        ServerKind::Steel => Ok(()),
    }
}

/// Eternal: a settings file the player may have edited: empty only when it
/// doesn't exist. Unreadable stops the start rather than rewriting it with
/// the client's keys alone (the player's motd, spawn protection, ... lost);
/// bytes that aren't UTF-8 are read as ISO-8859-1, as vanilla
/// `Settings.loadFromFile` falls back to (an older Notepad saves `motd=Café`
/// in the code page; read lossily, the é was replaced for good).
fn read_kept(path: &Path) -> Result<String, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8(bytes)
            .unwrap_or_else(|e| e.as_bytes().iter().map(|&b| char::from(b)).collect())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("Couldn't read {}: {e}", path.display())),
    }
}

/// Eternal: through a temporary file, so a crash can't cut it short.
fn write_replacing(path: &Path, text: &str) -> Result<(), String> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = std::path::PathBuf::from(temp);
    std::fs::write(&temp, text)
        .and_then(|()| pomme_dirs::rename_retrying(&temp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn apply_properties(p: &mut Properties, spec: &LaunchSpec, port: u16) {
    p.set("server-ip", "127.0.0.1");
    p.set("server-port", &port.to_string());
    p.set("online-mode", &spec.online_mode.to_string());
    p.set("gamemode", &spec.game_mode);
    p.set("difficulty", &spec.difficulty);
    p.set("hardcore", &spec.hardcore.to_string());
    p.set("view-distance", &spec.view_distance.to_string());
    p.set("simulation-distance", &spec.simulation_distance.to_string());
    p.set("max-players", "8");
    p.set("level-type", &spec.level_type);
    p.set("generate-structures", &spec.generate_structures.to_string());
    p.set("enable-status", "true");
    // Eternal: the player's own world: no whitelist to be left off (26.x
    // servers make one, empty, on first start).
    p.set("white-list", "false");
    p.set("enforce-whitelist", "false");
    // Eternal: chunks saved in the background, as vanilla's own
    // singleplayer does (a dedicated server waits on each write). Only for
    // a server that hasn't chosen yet.
    if p.get("sync-chunk-writes").is_none() {
        p.set("sync-chunk-writes", "false");
    }
    // The seed only matters before the world exists; later it reads its own.
    if p.get("level-seed").is_none_or(str::is_empty)
        && let Some(seed) = spec.seed
    {
        p.set("level-seed", &seed.to_string());
    }
    if p.get("motd").is_none() {
        p.set("motd", "Eternal Client singleplayer");
    }
}

fn ops_json(name: &str, uuid: &str) -> String {
    serde_json::json!([{ "uuid": uuid, "name": name, "level": 4, "bypassesPlayerLimit": true }])
        .to_string()
}

/// Sets a top-level `key = value` in TOML text (added when missing).
fn set_toml(text: &str, key: &str, value: &str) -> String {
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|l| {
            let t = l.trim_start();
            if !found && t.split('=').next().is_some_and(|k| k.trim() == key) && !t.starts_with('#')
            {
                found = true;
                format!("{key} = {value}")
            } else {
                l.to_owned()
            }
        })
        .collect();
    if !found {
        out.insert(0, format!("{key} = {value}"));
    }
    out.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_done_line_is_vanillas_last() {
        assert!(is_done_line(
            "[09:09:40] [Server thread/INFO]: Done (2.104s)! For help, type \"help\""
        ));
        assert!(!is_done_line(
            "[09:09:38] [Server thread/INFO]: Preparing level \"w\""
        ));
        assert!(!is_done_line("<Tester> Done (x)"));
    }

    #[test]
    fn exit_messages_are_plain_and_name_no_files() {
        let dir = std::env::temp_dir().join(format!("eternal-exit-{}", std::process::id()));
        let say = |lines: &[&str]| {
            exit_message(
                "exit status: 1",
                &lines.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>(),
                &dir,
            )
        };
        assert!(say(&["[main/ERROR]: Incompatible mods found!"]).contains("server mod"));
        assert!(say(&["java.lang.OutOfMemoryError: Java heap space"]).contains("memory"));
        assert!(say(&["/w/session.lock: already locked"]).contains("another program"));
        let other = say(&["at net.minecraft.server.Main.main(Main.java:1)"]);
        assert!(other.contains("stopped unexpectedly"));
        for text in [other, say(&["/a/b/c"])] {
            assert!(
                !text.contains('/') && !text.contains("exit status"),
                "{text}"
            );
            // The start path's plain_error lets it through as written.
            assert_eq!(crate::plain_error(&text), text);
        }
    }

    #[test]
    fn status_ping_reads_a_status_answer_and_not_a_close() {
        use std::io::Read as _;
        // A listener that answers like a vanilla server.
        let answering = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = answering.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = answering.accept().unwrap();
            let mut buf = [0u8; 64];
            let _ = s.read(&mut buf);
            let json = br#"{"version":{"name":"26.4","protocol":778}}"#;
            let mut out = vec![(json.len() + 2) as u8, 0x00, json.len() as u8];
            out.extend_from_slice(json);
            s.write_all(&out).unwrap();
        });
        assert!(answers_status(port, Duration::from_secs(2)));
        // One that closes status requests, as a server does before its
        // first tick.
        let closing = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = closing.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (s, _) = closing.accept().unwrap();
            drop(s);
        });
        assert!(!answers_status(port, Duration::from_secs(2)));
    }

    fn spec(world: &Path) -> LaunchSpec {
        LaunchSpec {
            kind: ServerKind::Fabric,
            java: Some("java".into()),
            java_args: vec!["-Xmx2G".into()],
            server_file: world.join("cached.jar"),
            world_dir: world.to_path_buf(),
            seed: Some(42),
            game_mode: "creative".into(),
            difficulty: "hard".into(),
            hardcore: false,
            level_type: "minecraft:normal".into(),
            generate_structures: true,
            view_distance: 12,
            simulation_distance: 8,
            online_mode: false,
            player: Some(("Tester".into(), "uuid-1".into())),
            allow_commands: true,
        }
    }

    #[test]
    fn writes_the_servers_settings_and_keeps_the_seed() {
        let saves = tempfile::tempdir().unwrap();
        let world = saves.path().join("New World");
        let dir = crate::world::server_dir(&world);
        std::fs::create_dir_all(&dir).unwrap();
        prepare(&dir, &spec(&world), 41000).unwrap();
        let p = Properties::parse(&std::fs::read_to_string(dir.join("server.properties")).unwrap());
        assert_eq!(p.get("server-port"), Some("41000"));
        assert_eq!(p.get("gamemode"), Some("creative"));
        assert_eq!(p.get("level-seed"), Some("42"));
        assert_eq!(p.get("white-list"), Some("false"));
        assert!(
            std::fs::read_to_string(dir.join("ops.json"))
                .unwrap()
                .contains("\"level\":4")
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("eula.txt")).unwrap(),
            "eula=true\n"
        );
        // A later start keeps the world's seed.
        let mut s = spec(&world);
        s.seed = Some(7);
        prepare(&dir, &s, 41001).unwrap();
        let p = Properties::parse(&std::fs::read_to_string(dir.join("server.properties")).unwrap());
        assert_eq!(p.get("level-seed"), Some("42"));
    }

    #[test]
    fn java_servers_keep_the_world_in_the_save_folder() {
        let saves = tempfile::tempdir().unwrap();
        let world = saves.path().join("W");
        std::fs::create_dir_all(crate::world::server_dir(&world)).unwrap();
        std::fs::write(world.join("cached.jar"), "jar").unwrap();
        let cmd = command(&spec(&world), &crate::world::server_dir(&world)).unwrap();
        let args: Vec<_> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args[0], "-Xmx2G");
        assert!(args.windows(2).any(|w| w[0] == "--world" && w[1] == "W"));
        // Relative to the server's folder, `<saves>/W/.server`.
        assert!(
            args.windows(2)
                .any(|w| w[0] == "--universe" && w[1] == "../..")
        );
        assert!(
            args.windows(2)
                .any(|w| w[0] == "-jar" && w[1] == "server.jar")
        );
    }

    #[test]
    fn a_world_name_outside_ascii_goes_through_the_properties() {
        let saves = tempfile::tempdir().unwrap();
        let world = saves.path().join("Мир 🌍");
        let dir = crate::world::server_dir(&world);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(world.join("cached.jar"), "jar").unwrap();
        prepare(&dir, &spec(&world), 41002).unwrap();
        let p = Properties::parse(&std::fs::read_to_string(dir.join("server.properties")).unwrap());
        assert_eq!(
            p.get("level-name"),
            Some("\\u041c\\u0438\\u0440 \\ud83c\\udf0d")
        );
        let cmd = command(&spec(&world), &dir).unwrap();
        assert!(!cmd.get_args().any(|a| a == "--world"));
        assert!(cmd.get_args().any(|a| a == "--universe"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stale_server_of_this_world_is_stopped_and_others_are_left() {
        let dir = tempfile::tempdir().unwrap();
        let mut ours = Command::new("sleep")
            .arg("60")
            .current_dir(dir.path())
            .spawn()
            .unwrap();
        std::fs::write(dir.path().join(PID_FILE), ours.id().to_string()).unwrap();
        stop_stale(dir.path());
        assert!(ours.try_wait().unwrap().is_some() || ours.wait().is_ok());
        assert!(!dir.path().join(PID_FILE).exists());

        let elsewhere = tempfile::tempdir().unwrap();
        let mut other = Command::new("sleep")
            .arg("60")
            .current_dir(elsewhere.path())
            .spawn()
            .unwrap();
        std::fs::write(dir.path().join(PID_FILE), other.id().to_string()).unwrap();
        stop_stale(dir.path());
        assert!(other.try_wait().unwrap().is_none());
        let _ = other.kill();
        let _ = other.wait();
    }

    #[test]
    fn reads_progress_and_sets_toml() {
        assert_eq!(
            progress_line("[12:00:01] [Server thread/INFO]: Preparing spawn area: 42%").as_deref(),
            Some("Preparing spawn area: 42%")
        );
        assert_eq!(
            progress_line("[12:00:01] [Server thread/INFO]: Some chatter"),
            None
        );
        assert_eq!(
            set_toml("a = 1\n# b = 2\nb = 3\n", "b", "4"),
            "a = 1\n# b = 2\nb = 4\n"
        );
        assert_eq!(
            set_toml("", "online_mode", "false"),
            "online_mode = false\n"
        );
    }
}

/// Eternal: the default `-Xms1G -Xmx4G`, sized to the machine: with the
/// game beside it, 4 GB on an 8 GB computer swapped hard or hit the Linux
/// OOM killer. A quarter of the RAM, 1-4 GB, and no `-Xms`. Arguments the
/// player changed are left as they are.
fn fit_memory(args: &[String], total_mb: Option<u64>) -> Vec<String> {
    let default = args.iter().any(|a| a == "-Xms1G") && args.iter().any(|a| a == "-Xmx4G");
    let Some(total_mb) = total_mb.filter(|_| default) else {
        return args.to_vec();
    };
    let heap_mb = (total_mb / 4 / 512 * 512).clamp(1024, 4096);
    args.iter()
        .filter(|a| *a != "-Xms1G")
        .map(|a| {
            if a == "-Xmx4G" {
                format!("-Xmx{heap_mb}M")
            } else {
                a.clone()
            }
        })
        .collect()
}

/// Eternal: the machine's RAM in MB, where it can be read.
fn total_memory_mb() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let info = std::fs::read_to_string("/proc/meminfo").ok()?;
        let kb: u64 = info
            .lines()
            .find_map(|l| l.strip_prefix("MemTotal:"))?
            .trim()
            .trim_end_matches("kB")
            .trim()
            .parse()
            .ok()?;
        Some(kb / 1024)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: `status` is sized as the call requires and written by it.
        unsafe {
            let mut status: MEMORYSTATUSEX = std::mem::zeroed();
            status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            (GlobalMemoryStatusEx(&mut status) != 0).then(|| status.ullTotalPhys / (1024 * 1024))
        }
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    None
}

#[cfg(test)]
mod memory_tests {
    use super::fit_memory;

    #[test]
    fn the_default_heap_follows_the_machine_and_edits_stay() {
        let args: Vec<String> = ["-Xms1G", "-Xmx4G", "-XX:+UseG1GC"]
            .map(String::from)
            .to_vec();
        assert_eq!(fit_memory(&args, Some(8192)), ["-Xmx2048M", "-XX:+UseG1GC"]);
        assert_eq!(
            fit_memory(&args, Some(32768)),
            ["-Xmx4096M", "-XX:+UseG1GC"]
        );
        assert_eq!(fit_memory(&args, Some(2048)), ["-Xmx1024M", "-XX:+UseG1GC"]);
        assert_eq!(fit_memory(&args, None), args);
        let edited: Vec<String> = ["-Xmx6G"].map(String::from).to_vec();
        assert_eq!(fit_memory(&edited, Some(8192)), edited);
    }
}

/// Eternal: on Linux, the server is told to stop (SIGTERM: it saves and
/// shuts down) when the game's process ends, crash or kill included; it
/// kept running with the world's lock and gigabytes of memory. The kernel
/// sends the signal when the *thread* that spawned it exits, so spawns go
/// through one thread that lives as long as the game.
#[cfg(target_os = "linux")]
fn spawn_tied(mut cmd: Command) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt;
    use std::sync::mpsc;
    type Request = (Command, mpsc::Sender<std::io::Result<Child>>);
    static SPAWNER: std::sync::OnceLock<Mutex<mpsc::Sender<Request>>> = std::sync::OnceLock::new();
    let parent = std::process::id() as libc::pid_t;
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // The game died between fork and prctl: no signal will come.
            if libc::getppid() != parent {
                libc::_exit(1);
            }
            Ok(())
        });
    }
    let spawner = SPAWNER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Request>();
        let _ = std::thread::Builder::new()
            .name("server-spawner".to_owned())
            .spawn(move || {
                for (mut cmd, reply) in rx {
                    let _ = reply.send(cmd.spawn());
                }
            });
        Mutex::new(tx)
    });
    let (reply, result) = mpsc::channel();
    let sent = spawner
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .send((cmd, reply));
    match sent {
        Ok(()) => result
            .recv()
            .unwrap_or_else(|_| Err(std::io::Error::other("the spawner thread stopped"))),
        Err(mpsc::SendError((mut cmd, _))) => cmd.spawn(),
    }
}

#[cfg(not(target_os = "linux"))]
fn spawn_tied(mut cmd: Command) -> std::io::Result<Child> {
    cmd.spawn()
}

/// A crash report written in the last two minutes: this stop's, not an
/// earlier one's.
fn fresh_crash_report(reports: &Path) -> bool {
    std::fs::read_dir(reports).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age < Duration::from_secs(120))
        })
    })
}

/// Eternal: why the server stopped, said for the player. The usual causes
/// (a server mod built for another version, the world open elsewhere, too
/// little memory, a Java too old) in plain words; the server's last lines
/// and where its crash report is go to the game's log, not the screen.
fn exit_message(status: &str, log: &[String], dir: &Path) -> String {
    let tail: Vec<&str> = log
        .iter()
        .rev()
        .take(12)
        .rev()
        .map(String::as_str)
        .collect();
    let reports = dir.join("crash-reports");
    tracing::warn!(
        "The local server stopped ({status}); its last lines:\n{}{}",
        tail.join("\n"),
        if reports.is_dir() {
            format!("\nCrash reports: {}", reports.display())
        } else {
            String::new()
        }
    );
    let has = |needles: &[&str]| log.iter().any(|l| needles.iter().any(|n| l.contains(n)));
    if has(&["Incompatible mods found", "Mixin apply", "requires version"]) {
        "A server mod doesn't work with this version of Minecraft. Remove it in the world's \
         Server Settings."
            .into()
    } else if has(&["session.lock"]) {
        // Vanilla `selectWorld.access_failure`'s cause.
        "The world is open in another program. Close it and try again.".into()
    } else if has(&[
        "Could not reserve enough space",
        "OutOfMemoryError",
        "Cannot allocate memory",
    ]) {
        "The server ran out of memory. Give it more with -Xmx in the world's Server Settings \
         (Java Arguments), or close other programs."
            .into()
    } else if has(&["UnsupportedClassVersionError"]) {
        "The server needs a newer Java than the one it was started with.".into()
    } else if fresh_crash_report(&reports) {
        "The server crashed. Its crash report is in the world's folder, and the details are \
         in the game's log."
            .into()
    } else {
        "The server stopped unexpectedly. The details are in the game's log.".into()
    }
}
