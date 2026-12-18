//! The integrated server, as the rest of the client sees it.
//!
//! This is the only module that knows whether SteelMC is compiled in, so the
//! app phases can carry a world without a `cfg` at every construction site.

/// Whether this build can open a world.
pub const AVAILABLE: bool = cfg!(feature = "singleplayer");

/// The protocol the integrated server speaks.
#[cfg(feature = "singleplayer")]
pub const PROTOCOL: i32 = pomme_singleplayer::PROTOCOL;
#[cfg(not(feature = "singleplayer"))]
pub const PROTOCOL: i32 = pomme_protocol::version::NATIVE.protocol;

/// Shown wherever the feature is compiled out.
pub const UNAVAILABLE_MESSAGE: &str = "This build was compiled without singleplayer.";

#[cfg(feature = "singleplayer")]
mod steel {
    use std::fs::{File, OpenOptions, TryLockError};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use eternal_net_client::net::conn::{MemoryEnd, memory_pipes};
    use eternal_terrain::distant::pregen::TerrainSource;
    pub use pomme_singleplayer::can_open;
    use pomme_singleplayer::{
        Difficulty, GameType, LaunchOptions, PendingWorld, Progress, ServerTransport, WorldHandle,
        WorldOptions, launch,
    };

    use crate::ui::world_list::{self, WorldSummary};

    /// Holds the world folder for the session. Two clients writing the same
    /// region files corrupts the save. Released when the file handle drops.
    struct SessionLock {
        _file: File,
    }

    impl SessionLock {
        fn take(dir: &Path) -> Result<Self, String> {
            let file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(dir.join("session.lock"))
                .map_err(|error| format!("Could not open the world's session lock: {error}"))?;
            file.try_lock().map_err(|error| match error {
                // Vanilla `selectWorld.locked`.
                TryLockError::WouldBlock => {
                    "Locked by another running instance of Minecraft.".to_owned()
                }
                TryLockError::Error(error) => {
                    format!("Could not lock the world's session lock: {error}")
                }
            })?;
            Ok(Self { _file: file })
        }
    }

    enum Server {
        Starting(PendingWorld),
        /// Dropping the handle stops the server and saves.
        Running(WorldHandle),
    }

    /// The integrated server for this session.
    pub struct World {
        // Declared first so the server saves and stops before the lock is
        // released, not after.
        server: Server,
        _lock: SessionLock,
        dir: PathBuf,
        /// Eternal: the worlds' generators for distant terrain, kept once
        /// the server has them so the game sees one source throughout.
        terrain: std::sync::OnceLock<Arc<dyn TerrainSource>>,
    }

    /// Eternal: SteelMC's generators as distant terrain's source.
    struct SteelTerrain(Arc<pomme_singleplayer::TerrainPreviews>);

    impl TerrainSource for SteelTerrain {
        fn extent(&self, dimension: &str) -> Option<(i32, i32)> {
            self.0.extent(dimension)
        }

        fn generate_tile(
            &self,
            dimension: &str,
            min: eternal_world::position::ChunkPos,
            size: i32,
        ) -> Option<Vec<eternal_terrain::distant::pregen::SourceColumn>> {
            let tile = self.0.generate_tile(dimension, min.x, min.z, size)?;
            Some(
                tile.into_iter()
                    .map(|(x, z, column)| {
                        (
                            eternal_world::position::ChunkPos { x, z },
                            column.sections,
                            column.min_y,
                        )
                    })
                    .collect(),
            )
        }
    }

    impl World {
        /// Advances a starting world and watches a running one, returning the
        /// reason the server is gone.
        pub fn poll(&mut self) -> Result<(), String> {
            match &mut self.server {
                Server::Starting(pending) => match pending.poll() {
                    Progress::Starting => Ok(()),
                    Progress::Ready(handle) => {
                        self.server = Server::Running(handle);
                        Ok(())
                    }
                    Progress::Failed(error) => Err(error),
                },
                Server::Running(handle) if handle.is_finished() => {
                    Err("The integrated server stopped unexpectedly.".to_owned())
                }
                Server::Running(_) => Ok(()),
            }
        }

        fn handle(&self) -> Option<&WorldHandle> {
            match &self.server {
                Server::Starting(pending) => pending.handle(),
                Server::Running(handle) => Some(handle),
            }
        }

        /// Has the server stream as far as the client renders.
        pub fn set_view_distance(&self, view_distance: u8) {
            if let Some(handle) = self.handle() {
                handle.set_view_distance(view_distance);
            }
        }

        /// Eternal: has the server simulate as far as the Simulation
        /// Distance option says.
        pub fn set_simulation_distance(&self, simulation_distance: u8) {
            if let Some(handle) = self.handle() {
                handle.set_simulation_distance(simulation_distance);
            }
        }

        /// Eternal: freezes the server while the pause screen is open.
        pub fn set_paused(&self, paused: bool) {
            if let Some(handle) = self.handle() {
                handle.set_paused(paused);
            }
        }

        /// Eternal: Open to LAN; see `pomme_singleplayer::WorldHandle`.
        pub fn open_lan(&self, port: u16, motd: &str, signed_in: bool) -> Result<u16, String> {
            self.handle()
                .ok_or_else(|| "The world is still starting".to_owned())?
                .open_lan(port, motd, signed_in)
        }

        /// Eternal: stops Open to LAN.
        pub fn close_lan(&self) {
            if let Some(handle) = self.handle() {
                handle.close_lan();
            }
        }

        /// Asks the server to save and stop, whether or not it finished
        /// starting. Returns without waiting.
        pub fn begin_close(&self) {
            if let Some(handle) = self.handle() {
                handle.begin_shutdown();
            }
        }

        /// Whether the server has finished saving and stopped.
        pub fn is_closed(&self) -> bool {
            self.handle().is_none_or(WorldHandle::is_finished)
        }

        /// The save folder.
        pub fn dir(&self) -> &Path {
            &self.dir
        }

        /// Eternal: the world's generators, for distant terrain past what
        /// the server streams, once the server is up.
        pub fn terrain_source(&self) -> Option<Arc<dyn TerrainSource>> {
            if let Some(source) = self.terrain.get() {
                return Some(Arc::clone(source));
            }
            let previews = self.handle()?.terrain_previews()?;
            Some(Arc::clone(self.terrain.get_or_init(|| {
                Arc::new(SteelTerrain(previews)) as Arc<dyn TerrainSource>
            })))
        }
    }

    /// Eternal: resolves the plugins `world` lists to libraries.
    fn server_plugin_specs(
        world: &WorldSummary,
        dir: &Path,
    ) -> Result<Vec<pomme_singleplayer::ServerPluginSpec>, String> {
        if world.server_plugins.is_empty() {
            return Ok(Vec::new());
        }
        let folder = eternal_client_services::server_plugins::dir_for_save(dir)
            .ok_or_else(|| "Cannot find the server_plugins folder".to_owned())?;
        let installed = eternal_server_plugin_api::manifest::discover(&folder);
        let plan =
            eternal_client_services::server_plugins::plan_open(&world.server_plugins, &installed)?;
        for warning in &plan.warnings {
            tracing::warn!("{warning}");
        }
        Ok(plan
            .libraries
            .into_iter()
            .map(|(id, library)| pomme_singleplayer::ServerPluginSpec { id, library })
            .collect())
    }

    /// Starts `world` and hands back the client's end of the pipe.
    pub fn open(
        world: &WorldSummary,
        dir: &Path,
        view_distance: u8,
        simulation_distance: u8,
    ) -> Result<(World, MemoryEnd), String> {
        if world.incompatible {
            // Vanilla `selectWorld.incompatible.description`.
            return Err(format!(
                "This world cannot be opened in this version.
It was last played in version {}.",
                world.version
            ));
        }
        // Eternal: the world's server plugins must all be installed, or its
        // terrain would generate differently.
        let server_plugins = server_plugin_specs(world, dir)?;
        let lock = SessionLock::take(dir)?;
        let (client, server) = memory_pipes();

        // An empty seed means the server picks one on first launch and keeps it
        // in its own level data from then on.
        let seed = world_list::parse_seed(&world.seed).unwrap_or_else(|| fastrand::i64(..));

        let pending = launch(LaunchOptions {
            save_path: dir.to_path_buf(),
            seed,
            view_distance,
            simulation_distance,
            game_mode: match world.game_mode {
                world_list::GameMode::Survival => GameType::Survival,
                world_list::GameMode::Creative => GameType::Creative,
            },
            difficulty: match world.difficulty {
                world_list::Difficulty::Peaceful => Difficulty::Peaceful,
                world_list::Difficulty::Easy => Difficulty::Easy,
                world_list::Difficulty::Normal => Difficulty::Normal,
                world_list::Difficulty::Hard => Difficulty::Hard,
            },
            allow_commands: world.allow_commands,
            world: WorldOptions {
                superflat: world.opts.superflat,
                hardcore: world.hardcore,
                generate_structures: world.opts.generate_structures,
                bonus_chest: world.opts.bonus_chest,
            },
            server_plugins,
            transport: ServerTransport {
                read: Box::new(server.rx),
                write: Box::new(server.tx),
            },
        });

        Ok((
            World {
                server: Server::Starting(pending),
                _lock: lock,
                dir: dir.to_path_buf(),
                terrain: std::sync::OnceLock::new(),
            },
            client,
        ))
    }
}

#[cfg(not(feature = "singleplayer"))]
mod steel {
    use std::path::Path;

    use eternal_net_client::net::conn::MemoryEnd;

    use crate::ui::world_list::WorldSummary;

    /// Uninhabited without the feature, so `Option<World>` costs nothing and
    /// the compiler proves every singleplayer arm dead.
    pub enum World {}

    impl World {
        pub const fn poll(&mut self) -> Result<(), String> {
            match *self {}
        }

        pub const fn set_view_distance(&self, _view_distance: u8) {
            match *self {}
        }

        pub const fn set_simulation_distance(&self, _simulation_distance: u8) {
            match *self {}
        }

        pub const fn set_paused(&self, _paused: bool) {
            match *self {}
        }

        pub fn open_lan(&self, _port: u16, _motd: &str, _signed_in: bool) -> Result<u16, String> {
            match *self {}
        }

        pub fn close_lan(&self) {
            match *self {}
        }

        pub const fn begin_close(&self) {
            match *self {}
        }

        pub const fn is_closed(&self) -> bool {
            match *self {}
        }

        pub const fn dir(&self) -> &Path {
            match *self {}
        }

        pub fn terrain_source(
            &self,
        ) -> Option<std::sync::Arc<dyn eternal_terrain::distant::pregen::TerrainSource>> {
            match *self {}
        }
    }

    pub const fn can_open(_dir: &Path) -> bool {
        true
    }

    pub fn open(
        _world: &WorldSummary,
        _dir: &Path,
        _view_distance: u8,
        _simulation_distance: u8,
    ) -> Result<(World, MemoryEnd), String> {
        Err(super::UNAVAILABLE_MESSAGE.to_owned())
    }
}

pub use steel::can_open;

/// Starts SteelMC for `dir` in this process.
pub fn open(
    summary: &WorldSummary,
    dir: &Path,
    view_distance: u8,
    simulation_distance: u8,
) -> Result<(World, MemoryEnd), String> {
    steel::open(summary, dir, view_distance, simulation_distance)
        .map(|(world, end)| (World::Steel(world), end))
}

/// Eternal: a singleplayer world's server: SteelMC in this process, or a
/// downloaded one (Fabric, Paper, Pumpkin) in its own
/// ([`crate::local_server`]).
pub enum World {
    Steel(steel::World),
    Local(crate::local_server::LocalWorld),
}

impl World {
    /// Advances a starting world and watches a running one, returning the
    /// reason the server is gone.
    pub fn poll(&mut self) -> Result<(), String> {
        match self {
            Self::Steel(w) => w.poll(),
            Self::Local(w) => w.poll(),
        }
    }

    /// Eternal: server mods turned off to start the world, for a toast.
    pub fn take_notice(&self) -> Option<String> {
        match self {
            Self::Steel(_) => None,
            Self::Local(w) => w.take_notice(),
        }
    }

    /// What a starting downloaded server is doing, for the loading screen.
    pub fn status(&self) -> Option<String> {
        match self {
            Self::Steel(_) => None,
            Self::Local(w) => Some(w.status()),
        }
    }

    /// Eternal: the player is in the world (once per join).
    pub fn on_joined(&self) {
        if let Self::Local(w) = self {
            w.on_joined();
        }
    }

    /// Eternal: how far a starting server's download is.
    pub fn progress(&self) -> Option<f32> {
        match self {
            Self::Steel(_) => None,
            Self::Local(w) => w.progress(),
        }
    }

    pub fn set_view_distance(&self, view_distance: u8) {
        if let Self::Steel(w) = self {
            w.set_view_distance(view_distance);
        }
    }

    pub fn set_simulation_distance(&self, simulation_distance: u8) {
        if let Self::Steel(w) = self {
            w.set_simulation_distance(simulation_distance);
        }
    }

    /// A downloaded server keeps running behind the pause screen, as a
    /// dedicated server does.
    pub fn set_paused(&self, paused: bool) {
        if let Self::Steel(w) = self {
            w.set_paused(paused);
        }
    }

    pub fn open_lan(&self, port: u16, motd: &str, signed_in: bool) -> Result<u16, String> {
        match self {
            Self::Steel(w) => w.open_lan(port, motd, signed_in),
            Self::Local(_) => Err("Open to LAN isn't available on this world's server yet.".into()),
        }
    }

    pub fn close_lan(&self) {
        if let Self::Steel(w) = self {
            w.close_lan();
        }
    }

    pub fn begin_close(&self) {
        match self {
            Self::Steel(w) => w.begin_close(),
            Self::Local(w) => w.begin_close(),
        }
    }

    pub fn is_closed(&self) -> bool {
        match self {
            Self::Steel(w) => w.is_closed(),
            Self::Local(w) => w.is_closed(),
        }
    }

    pub fn dir(&self) -> &Path {
        match self {
            Self::Steel(w) => w.dir(),
            Self::Local(w) => w.dir(),
        }
    }

    /// Eternal: the own server's loopback port, for sharing with friends.
    pub fn local_port(&self) -> Option<u16> {
        match self {
            Self::Steel(_) => None,
            Self::Local(w) => w.port(),
        }
    }

    pub fn terrain_source(
        &self,
    ) -> Option<std::sync::Arc<dyn eternal_terrain::distant::pregen::TerrainSource>> {
        match self {
            Self::Steel(w) => w.terrain_source(),
            Self::Local(_) => None,
        }
    }
}

use std::path::Path;

use eternal_net_client::net::conn::MemoryEnd;

use crate::ui::world_list::WorldSummary;

#[cfg(test)]
mod protocol_tests {
    #[test]
    fn integrated_server_is_joinable() {
        assert!(pomme_protocol::version::joinable(super::PROTOCOL));
    }
}
