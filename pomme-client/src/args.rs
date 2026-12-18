use clap::Parser;
use eternal_client_services::dirs::DataDirs;

#[derive(Parser, Debug)]
#[command(name = "eternal-client", about = "Minecraft client")]
pub struct LaunchArgs {
    #[arg(long)]
    pub version: Option<String>,

    /// Initial window width in pixels, as vanilla's (windowed mode).
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    width: Option<u32>,

    /// Initial window height in pixels, as vanilla's (windowed mode).
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    height: Option<u32>,

    #[arg(long)]
    pub username: Option<String>,

    #[arg(long)]
    pub uuid: Option<String>,

    #[arg(long)]
    pub access_token: Option<String>,

    /// Which stored Microsoft account to restore, by uuid, when there are
    /// several (Eternal Client's launcher passes the one picked there). It
    /// only chooses among accounts already signed in on this computer.
    #[arg(long)]
    pub account: Option<String>,

    /// Eternal: plays as the stored Microsoft account in a dev or harness
    /// build too, which otherwise plays offline (for timing on real servers).
    #[arg(long)]
    pub signed_in: bool,

    /// Passed by the old launcher, which keeps its own copies of the client
    /// up to date; it turns off the client's own update.
    #[arg(long)]
    pub launch_token: Option<String>,

    /// Starts this build as it is, without updating it first: the way to the
    /// Client Updates option when the newest build won't start.
    #[arg(long)]
    pub no_update: bool,

    /// Starts without loading the native plugins in the `plugins` folder,
    /// e.g. when one keeps the game from starting.
    #[arg(long)]
    pub no_plugins: bool,

    #[arg(long)]
    pub assets_dir: Option<String>,

    #[arg(long)]
    pub versions_dir: Option<String>,

    #[arg(long)]
    pub game_dir: Option<String>,

    #[arg(long, conflicts_with = "quick_access_singleplayer")]
    pub quick_access_multiplayer: Option<String>,

    /// Eternal: joins this server at launch, as `--quick-access-multiplayer`.
    #[arg(long, value_name = "ADDRESS", conflicts_with_all = ["quick_access_singleplayer", "quick_access_multiplayer"])]
    pub server: Option<String>,

    /// Eternal: plays from `profiles/<NAME>` in the data folder instead of
    /// `profiles/default`, with its own settings, worlds and packs; the
    /// game's assets and caches stay shared. Ignored with `--game-dir`.
    #[arg(long, value_name = "NAME")]
    pub profile: Option<String>,

    /// Eternal: a second game window for testing or tiling: logs to
    /// `logs/latest-<NAME>.log`, never writes the settings files, keeps out
    /// of Discord and shows NAME in the window title.
    #[arg(long, value_name = "NAME")]
    pub instance: Option<String>,

    /// Eternal: starts with every sound at zero, without changing the
    /// saved volumes.
    #[arg(long)]
    pub mute: bool,

    /// Eternal: no Discord Rich Presence this run.
    #[arg(long)]
    pub no_discord: bool,

    /// Eternal: the window's title.
    #[arg(long, value_name = "TITLE")]
    pub window_title: Option<String>,

    /// Eternal: where the window opens, `X,Y` in screen pixels.
    #[arg(long, value_name = "X,Y", value_parser = parse_window_pos)]
    pub window_pos: Option<(i32, i32)>,

    /// Opens the singleplayer world in this save folder (vanilla
    /// `--quickPlaySingleplayer`).
    #[arg(long)]
    pub quick_access_singleplayer: Option<String>,

    /// Joins the quick-access world, or else the fixed-seed bench world, runs
    /// the chunk-load benchmark at this render distance, writes
    /// `chunk_load.json` and exits.
    #[arg(
        long,
        value_name = "RD",
        value_parser = clap::value_parser!(u32)
            .range(eternal_client_core::benchmark::CHUNK_LOAD_MIN_RD as i64 + 1
                ..=eternal_world::chunk::MAX_VIEW_DISTANCE as i64)
    )]
    pub chunk_bench: Option<u32>,

    /// Runs `--chunk-bench` with no window or GPU: chunks are meshed but not
    /// uploaded or drawn.
    #[arg(long, requires = "chunk_bench")]
    pub headless: bool,

    /// Runs the headless CPU benchmarks (optionally only those whose id
    /// contains the filter) and exits.
    #[cfg(feature = "cpu-bench")]
    #[arg(long, value_name = "FILTER")]
    pub cpu_bench: Option<Option<String>>,

    /// Prints an order-independent hash of the mesher's output for each bench
    /// scene, and exits.
    #[cfg(feature = "cpu-bench")]
    #[arg(long)]
    pub mesh_hash: bool,

    /// Serves the test harness on this localhost port.
    #[cfg(feature = "test-harness")]
    #[arg(long, value_name = "PORT")]
    pub harness_port: Option<u16>,

    /// Runs a test-harness script, then exits with its result.
    #[cfg(feature = "test-harness")]
    #[arg(long, value_name = "FILE")]
    pub harness_script: Option<std::path::PathBuf>,

    /// Where a harness script writes its report and screenshots.
    #[cfg(feature = "test-harness")]
    #[arg(long, value_name = "DIR")]
    pub harness_out: Option<std::path::PathBuf>,

    /// Records every frame the server sends, before translation, into this
    /// file (`pomme_protocol::capture`).
    #[cfg(feature = "test-harness")]
    #[arg(long, value_name = "FILE")]
    pub capture_frames: Option<std::path::PathBuf>,
}

/// The launch arguments' file on a phone, in the app's own storage.
pub const LAUNCH_FILE: &str = "launch.txt";

impl LaunchArgs {
    /// Arguments written out as on a command line, whitespace-separated, for
    /// phones, which start without an argv.
    pub fn from_words(text: &str) -> Result<Self, clap::Error> {
        Self::try_parse_from(std::iter::once("pomme").chain(text.split_whitespace()))
    }

    /// [`Self::from_words`] read from `path` (a [`LAUNCH_FILE`]), which the
    /// phone dev recipes write. A missing file is no arguments; a bad one is
    /// logged and ignored.
    pub fn from_file(path: &std::path::Path) -> Self {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        Self::from_words(&text).unwrap_or_else(|e| {
            tracing::error!("{}: {e}", path.display());
            Self::from_words("").expect("no arguments always parse")
        })
    }

    pub fn quick_play(&self) -> Option<crate::app::QuickPlay> {
        self.quick_access_multiplayer
            .clone()
            .or_else(|| self.server.clone())
            .map(crate::app::QuickPlay::Multiplayer)
            .or(self
                .quick_access_singleplayer
                .clone()
                .map(crate::app::QuickPlay::Singleplayer))
    }

    pub fn data_dirs(&self, version: &str) -> DataDirs {
        let profile = self
            .profile
            .as_deref()
            .filter(|_| self.game_dir.is_none())
            .map(|name| {
                pomme_dirs::layout()
                    .profiles()
                    .join(name)
                    .to_string_lossy()
                    .into_owned()
            });
        DataDirs::resolve(
            version,
            self.assets_dir.as_deref(),
            self.versions_dir.as_deref(),
            self.game_dir.as_deref().or(profile.as_deref()),
        )
    }

    /// Eternal: the flags the app reads once running ([`LaunchExtras`]).
    /// The window's width: `--width`, else vanilla's 854.
    pub fn width(&self) -> u32 {
        self.width.unwrap_or(854)
    }

    /// The window's height: `--height`, else vanilla's 480.
    pub fn height(&self) -> u32 {
        self.height.unwrap_or(480)
    }

    pub fn extras(&self) -> LaunchExtras {
        LaunchExtras {
            size_in_pixels: self.width.is_some() || self.height.is_some(),
            instance: self.instance.clone(),
            mute: self.mute,
            no_discord: self.no_discord || self.instance.is_some(),
            window_title: self.window_title.clone().or_else(|| {
                self.instance
                    .as_ref()
                    .map(|name| format!("{} ({name})", eternal_client_core::APP_NAME))
            }),
            window_pos: self.window_pos,
        }
    }

    /// No asset or version folder was passed. A launcher that passes them owns
    /// them, and an older one still uses the old layout.
    pub fn owns_data_folder(&self) -> bool {
        self.assets_dir.is_none() && self.versions_dir.is_none()
    }
}

/// Eternal: launch flags read while the game runs, set once at startup.
#[derive(Clone, Debug, Default)]
pub struct LaunchExtras {
    pub instance: Option<String>,
    pub mute: bool,
    pub no_discord: bool,
    pub window_title: Option<String>,
    pub window_pos: Option<(i32, i32)>,
    /// Eternal: `--width`/`--height` were given, which a launcher means in
    /// pixels as vanilla reads them; the default size is in logical pixels so
    /// it isn't tiny on a high-DPI screen.
    pub size_in_pixels: bool,
}

static EXTRAS: std::sync::OnceLock<LaunchExtras> = std::sync::OnceLock::new();

impl LaunchExtras {
    pub fn set(self) {
        let _ = EXTRAS.set(self);
    }

    pub fn get() -> &'static LaunchExtras {
        static NONE: LaunchExtras = LaunchExtras {
            instance: None,
            mute: false,
            no_discord: false,
            window_title: None,
            window_pos: None,
            size_in_pixels: false,
        };
        EXTRAS.get().unwrap_or(&NONE)
    }
}

fn parse_window_pos(text: &str) -> Result<(i32, i32), String> {
    let (x, y) = text
        .split_once(',')
        .ok_or_else(|| "expected X,Y".to_owned())?;
    let parse = |v: &str| v.trim().parse::<i32>().map_err(|e| e.to_string());
    Ok((parse(x)?, parse(y)?))
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::LaunchArgs;

    #[test]
    fn launch_words_parse_like_argv() {
        let args = LaunchArgs::from_words(
            "--username Tester\n--quick-access-multiplayer 10.0.2.2:25565\n",
        )
        .unwrap();
        assert_eq!(args.username.as_deref(), Some("Tester"));
        assert_eq!(
            args.quick_access_multiplayer.as_deref(),
            Some("10.0.2.2:25565")
        );
        assert!(LaunchArgs::from_words("").unwrap().username.is_none());
        assert!(LaunchArgs::from_words("--no-such-flag").is_err());
    }

    #[test]
    fn instance_flags_parse() {
        let args = LaunchArgs::try_parse_from([
            "pomme",
            "--instance",
            "bot-1",
            "--server",
            "localhost:25565",
            "--window-pos",
            "100, -20",
            "--mute",
        ])
        .unwrap();
        assert!(matches!(
            args.quick_play(),
            Some(crate::app::QuickPlay::Multiplayer(address)) if address == "localhost:25565"
        ));
        let extras = args.extras();
        assert_eq!(extras.window_pos, Some((100, -20)));
        assert!(extras.mute);
        // An instance stays out of Discord and names itself in the title.
        assert!(extras.no_discord);
        assert_eq!(
            extras.window_title.as_deref(),
            Some("Eternal Client (bot-1)")
        );
        assert!(LaunchArgs::try_parse_from(["pomme", "--window-pos", "100"]).is_err());
        assert!(
            LaunchArgs::try_parse_from([
                "pomme",
                "--server",
                "a",
                "--quick-access-multiplayer",
                "b"
            ])
            .is_err()
        );
    }

    #[test]
    fn window_size_defaults_each_side_to_vanilla() {
        for (argv, size) in [
            (&[][..], (854, 480)),
            (&["--width", "1280", "--height", "720"], (1280, 720)),
            (&["--width", "1280"], (1280, 480)),
            (&["--height", "720"], (854, 720)),
        ] {
            let args = LaunchArgs::try_parse_from(["pomme"].iter().chain(argv)).unwrap();
            assert_eq!((args.width(), args.height()), size, "{argv:?}");
            assert_eq!(args.extras().size_in_pixels, !argv.is_empty());
        }
    }

    #[test]
    fn chunk_bench_takes_a_render_distance_above_the_reset() {
        let words = |text| LaunchArgs::from_words(text).map(|a| a.chunk_bench);
        assert_eq!(words("--chunk-bench 16").unwrap(), Some(16));
        assert_eq!(
            words("--chunk-bench 8 --quick-access-multiplayer localhost").unwrap(),
            Some(8)
        );
        // The reset distance itself would time an empty load.
        assert!(words("--chunk-bench 2 --quick-access-singleplayer World").is_err());
        assert!(words("--chunk-bench 129 --quick-access-singleplayer World").is_err());
        assert!(words("--headless --quick-access-singleplayer World").is_err());
    }
}

/// Whether `args` leave the update on. Not when the old launcher started the
/// client: that keeps its own copies under `launcher/clients`.
pub fn wants_update(args: &LaunchArgs) -> bool {
    #[cfg(feature = "test-harness")]
    if args.harness_script.is_some() {
        return false;
    }
    // A `--chunk-bench` run measures the binary it was started with.
    !args.no_update && args.launch_token.is_none() && args.chunk_bench.is_none()
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn a_launch_can_turn_the_update_off() {
        let wanted = |words| wants_update(&LaunchArgs::from_words(words).unwrap());
        assert!(wanted(""));
        assert!(!wanted("--no-update"));
        assert!(!wanted("--launch-token abc"));
        assert!(!wanted("--chunk-bench 16"));
    }
}
