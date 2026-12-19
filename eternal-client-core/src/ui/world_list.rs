//! Singleplayer saves on disk.
//!
//! Each save is a directory under `<game_dir>/saves` holding a sidecar file
//! that pomme owns. The embedded server keeps the seed, difficulty, game rules
//! and generation settings once a world exists; everything the world list
//! shows and the server has no field for lives here.
//!
//! Display name and directory name are separate, as in vanilla: renaming a
//! world rewrites the name and leaves its folder alone.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::text_edit::floor_char_boundary;

const SIDECAR: &str = "pomme_level.json";
const MAX_FILE_NAME: usize = 255;

/// Vanilla offers Hardcore as a third choice, but it is Survival plus a flag
/// rather than a mode of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameMode {
    Survival,
    Creative,
}

impl GameMode {
    /// Vanilla `gameMode.<name>`, as the world list's info line shows it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Survival => "Survival Mode",
            Self::Creative => "Creative Mode",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    Peaceful,
    Easy,
    #[default]
    Normal,
    Hard,
}

impl Difficulty {
    pub fn cycle(self) -> Self {
        match self {
            Self::Peaceful => Self::Easy,
            Self::Easy => Self::Normal,
            Self::Normal => Self::Hard,
            Self::Hard => Self::Peaceful,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Peaceful => "Peaceful",
            Self::Easy => "Easy",
            Self::Normal => "Normal",
            Self::Hard => "Hard",
        }
    }

    /// Vanilla `options.difficulty.<name>.info`.
    pub fn info(self) -> &'static str {
        match self {
            Self::Peaceful => {
                "No hostile mobs and only some neutral mobs spawn. Hunger bar doesn't deplete and \
                 health replenishes over time."
            }
            Self::Easy => {
                "Hostile mobs spawn but deal less damage. Hunger bar depletes and drains health \
                 down to 5 hearts."
            }
            Self::Normal => {
                "Hostile mobs spawn and deal standard damage. Hunger bar depletes and drains \
                 health down to half a heart."
            }
            Self::Hard => {
                "Hostile mobs spawn and deal more damage. Hunger bar depletes and drains all \
                 health."
            }
        }
    }
}

pub fn saves_dir(game_dir: &Path) -> PathBuf {
    game_dir.join("saves")
}

/// Vanilla `WorldOptions.parseSeed`: a decimal long when the text parses as
/// one, otherwise Java's string hash. `None` means the caller should pick a
/// random seed.
#[allow(dead_code, reason = "only a singleplayer build opens a world")]
/// Eternal: the seed a world was made with, from the server's own save:
/// 26.x keeps it in `data/minecraft/world_gen_settings.dat` (`data.seed`),
/// older versions in `level.dat` (`Data.WorldGenSettings.seed`). For
/// Re-Create, as vanilla copies it.
pub fn saved_seed(world: &Path) -> Option<i64> {
    fn read(path: &Path) -> Option<simdnbt::owned::NbtCompound> {
        use std::io::Read as _;
        let file = std::fs::File::open(path).ok()?;
        let mut bytes = Vec::new();
        // Save files are gzipped NBT; a few MB at most.
        flate2::read::GzDecoder::new(file)
            .take(16 << 20)
            .read_to_end(&mut bytes)
            .ok()?;
        match simdnbt::owned::read(&mut std::io::Cursor::new(&bytes[..])).ok()? {
            simdnbt::owned::Nbt::Some(base) => Some(base.as_compound()),
            simdnbt::owned::Nbt::None => None,
        }
    }
    read(&world.join("data/minecraft/world_gen_settings.dat"))
        .and_then(|root| root.compound("data")?.long("seed"))
        .or_else(|| {
            read(&world.join("level.dat")).and_then(|root| {
                root.compound("Data")?
                    .compound("WorldGenSettings")?
                    .long("seed")
            })
        })
}

pub fn parse_seed(seed: &str) -> Option<i64> {
    let seed = seed.trim();
    if seed.is_empty() {
        return None;
    }
    Some(
        seed.parse::<i64>()
            .unwrap_or_else(|_| i64::from(java_string_hash(seed))),
    )
}

/// Java's `String.hashCode`, which runs over UTF-16 code units, so a character
/// outside the basic plane contributes two rounds rather than one.
#[allow(dead_code, reason = "only a singleplayer build opens a world")]
fn java_string_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, unit| {
        h.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// Vanilla `WorldPresets`: Create World's World Type.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldType {
    #[default]
    Default,
    Superflat,
    LargeBiomes,
    Amplified,
}

impl WorldType {
    /// Vanilla `generator.minecraft.*`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Superflat => "Superflat",
            Self::LargeBiomes => "Large Biomes",
            Self::Amplified => "AMPLIFIED",
        }
    }

    /// `level-type` in a dedicated server's `server.properties`.
    pub fn level_type(self) -> &'static str {
        match self {
            Self::Default => "minecraft:normal",
            Self::Superflat => "minecraft:flat",
            Self::LargeBiomes => "minecraft:large_biomes",
            Self::Amplified => "minecraft:amplified",
        }
    }
}

/// Eternal: the Create World choices the generator needs again when the world
/// reopens.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldGenOptions {
    /// World Type: Superflat rather than Default. Kept beside `world_type`
    /// for SteelMC and for worlds saved before it.
    pub superflat: bool,
    /// Large Biomes and Amplified need a server running vanilla's own
    /// generator (Fabric, Paper); `None` in worlds saved before them.
    pub world_type: Option<WorldType>,
    pub generate_structures: bool,
    /// Only has an effect on the world's first launch.
    pub bonus_chest: bool,
}

impl Default for WorldGenOptions {
    fn default() -> Self {
        Self {
            superflat: false,
            world_type: None,
            generate_structures: true,
            bonus_chest: false,
        }
    }
}

impl WorldGenOptions {
    pub fn world_type(&self) -> WorldType {
        self.world_type.unwrap_or(if self.superflat {
            WorldType::Superflat
        } else {
            WorldType::Default
        })
    }

    pub fn set_world_type(&mut self, kind: WorldType) {
        self.world_type = Some(kind);
        self.superflat = kind == WorldType::Superflat;
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct WorldSummary {
    pub name: String,
    /// The save directory's name, filled from the path on load rather than
    /// stored, so a moved or renamed directory stays self-describing.
    #[serde(skip)]
    pub folder: String,
    /// Epoch millis, zero until the world has been opened.
    pub last_played: u64,
    pub game_mode: GameMode,
    pub hardcore: bool,
    pub allow_commands: bool,
    pub difficulty: Difficulty,
    /// Kept exactly as typed; parsed when the world is created.
    pub seed: String,
    /// Eternal: world type, structures and bonus chest.
    #[serde(default)]
    pub opts: WorldGenOptions,
    /// Eternal: the server plugins the world was created with, by id and
    /// version. They shape its terrain, so the world won't open without them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub server_plugins: Vec<eternal_server_plugin_api::manifest::PluginRef>,
    pub version: String,
    /// Vanilla `!LevelSummary::isCompatible`, checked on load rather than
    /// stored.
    #[serde(skip)]
    pub incompatible: bool,
    /// Fields other tools own, passed through untouched so a save from here
    /// doesn't strip them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

pub struct WorldList {
    pub worlds: Vec<WorldSummary>,
    saves_dir: PathBuf,
}

/// The summary of the save at `dir` (named `folder`), or `None` without a
/// readable sidecar.
/// Eternal: a deleted world's folder until its files are gone.
const DELETING_PREFIX: &str = ".deleting-";

fn remove_in_background(dir: std::path::PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("world-delete".into())
        .spawn(move || {
            if let Err(error) = std::fs::remove_dir_all(&dir) {
                tracing::error!("Failed to delete {}: {error}", dir.display());
            }
        });
    if let Err(error) = spawned {
        tracing::error!("Failed to start deleting a world: {error}");
    }
}

fn read_summary(dir: &Path, folder: &str) -> Option<WorldSummary> {
    let bytes = std::fs::read(dir.join(SIDECAR)).ok()?;
    let mut summary = match serde_json::from_slice::<WorldSummary>(&bytes) {
        Ok(summary) => summary,
        Err(e) => {
            tracing::warn!("World {folder}'s {SIDECAR} is damaged ({e}); listing what's readable");
            recovered_summary(&bytes, dir, folder)
        }
    };
    summary.incompatible = !crate::singleplayer::can_open(dir);
    summary.folder = folder.to_owned();
    Some(summary)
}

/// Eternal: a world whose summary is cut short (a crash while it was
/// rewritten) or has a field this build can't read stays in the list,
/// each readable field kept and the rest defaulted, instead of vanishing
/// with its region files intact.
fn recovered_summary(bytes: &[u8], dir: &Path, folder: &str) -> WorldSummary {
    let mut fields = match serde_json::from_slice::<serde_json::Value>(bytes) {
        Ok(serde_json::Value::Object(fields)) => fields,
        _ => Default::default(),
    };
    fn take<T: serde::de::DeserializeOwned>(
        fields: &mut serde_json::Map<String, serde_json::Value>,
        key: &str,
    ) -> Option<T> {
        serde_json::from_value(fields.remove(key)?).ok()
    }
    let modified = std::fs::metadata(dir)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64);
    WorldSummary {
        name: take(&mut fields, "name").unwrap_or_else(|| folder.to_owned()),
        folder: folder.to_owned(),
        last_played: take(&mut fields, "last_played").unwrap_or(modified),
        game_mode: take(&mut fields, "game_mode").unwrap_or(GameMode::Survival),
        hardcore: take(&mut fields, "hardcore").unwrap_or(false),
        allow_commands: take(&mut fields, "allow_commands").unwrap_or(false),
        difficulty: take(&mut fields, "difficulty").unwrap_or_default(),
        seed: take(&mut fields, "seed").unwrap_or_default(),
        opts: take(&mut fields, "opts").unwrap_or_default(),
        server_plugins: take(&mut fields, "server_plugins").unwrap_or_default(),
        version: take(&mut fields, "version").unwrap_or_default(),
        incompatible: false,
        extra: fields,
    }
}

impl WorldList {
    /// No worlds yet, for a list filled later by a background [`Self::scan`].
    pub fn empty(saves_dir: &Path) -> Self {
        Self {
            worlds: Vec::new(),
            saves_dir: saves_dir.to_path_buf(),
        }
    }

    /// Reads every save under `saves_dir`, most recently played first.
    /// Directories without a readable sidecar are skipped.
    pub fn scan(saves_dir: &Path) -> Self {
        let worlds = std::fs::read_dir(saves_dir)
            .into_iter()
            .flatten() // a missing saves directory is simply no worlds
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name();
                let name = name.to_str()?;
                // One a game closed while deleting: finished now.
                if name.starts_with(DELETING_PREFIX) {
                    remove_in_background(entry.path());
                    return None;
                }
                read_summary(&entry.path(), name)
            })
            .collect();
        let mut list = Self {
            worlds,
            saves_dir: saves_dir.to_path_buf(),
        };
        list.sort();
        list
    }

    /// Vanilla `LevelSummary::compareTo`.
    fn sort(&mut self) {
        self.worlds.sort_by(|a, b| {
            b.last_played
                .cmp(&a.last_played)
                .then_with(|| a.folder.cmp(&b.folder))
        });
    }

    pub fn get(&self, folder: &str) -> Option<&WorldSummary> {
        self.worlds.iter().find(|w| w.folder == folder)
    }

    /// Eternal: `folder` from the list, or read from disk when the list hasn't
    /// been scanned yet (the menu scans only when the world list opens, so a
    /// `--quick-play-singleplayer` launch would otherwise find nothing).
    pub fn get_or_load(&mut self, folder: &str) -> Option<&WorldSummary> {
        if self.get(folder).is_none() {
            // A quick-play identifier is one folder name, never a path.
            let plain = !folder.is_empty()
                && folder != "."
                && folder != ".."
                && !folder.contains(['/', '\\']);
            let summary = plain
                .then(|| read_summary(&self.saves_dir.join(folder), folder))
                .flatten()?;
            self.worlds.push(summary);
            self.sort();
        }
        self.get(folder)
    }

    /// A free directory name for `name`, deduplicated with a counter suffix.
    /// Vanilla `WorldCreationUiState::findResultFolder`.
    pub fn available_folder_name(&self, name: &str) -> String {
        let name = name.trim();
        let base = sanitize_name(if name.is_empty() { "New World" } else { name });
        let mut base = if is_reserved_name(&base) {
            format!("_{base}_")
        } else {
            base
        };

        // An existing " (N)" suffix continues from N rather than nesting.
        let mut count = 0u32;
        if let Some((stem, n)) = split_counter(&base) {
            base = stem;
            count = n;
        }
        base.truncate(floor_char_boundary(&base, MAX_FILE_NAME));

        loop {
            let candidate = if count == 0 {
                base.clone()
            } else {
                let suffix = format!(" ({count})");
                let mut stem = base.clone();
                stem.truncate(floor_char_boundary(&stem, MAX_FILE_NAME - suffix.len()));
                stem + &suffix
            };
            if !self.saves_dir.join(&candidate).exists() {
                return candidate;
            }
            count += 1;
        }
    }

    /// Writes a new save directory and its sidecar. `summary.folder` must
    /// already come from [`Self::available_folder_name`].
    pub fn create(&mut self, summary: WorldSummary) -> std::io::Result<PathBuf> {
        let dir = self.saves_dir.join(&summary.folder);
        std::fs::create_dir_all(&dir)?;
        self.save(&summary)?;
        self.worlds.push(summary);
        self.sort();
        Ok(dir)
    }

    pub fn rename(&mut self, folder: &str, new_name: &str) -> std::io::Result<()> {
        self.update(folder, |w| w.name = new_name.trim().to_owned())
    }

    pub fn touch_last_played(&mut self, folder: &str) -> std::io::Result<()> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.update(folder, |w| w.last_played = now)
    }

    /// Eternal: the folder is renamed out of the list at once and removed on
    /// a thread of its own: a played world's region files took seconds to
    /// delete on the frame thread (more with antivirus or a synced folder).
    pub fn delete(&mut self, folder: &str) -> std::io::Result<()> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let doomed = self
            .saves_dir
            .join(format!("{DELETING_PREFIX}{folder}-{nanos}"));
        eternal_core::util::rename_retrying(&self.saves_dir.join(folder), &doomed)?;
        self.worlds.retain(|w| w.folder != folder);
        remove_in_background(doomed);
        Ok(())
    }

    fn update(
        &mut self,
        folder: &str,
        edit: impl FnOnce(&mut WorldSummary),
    ) -> std::io::Result<()> {
        let Some(i) = self.worlds.iter().position(|w| w.folder == folder) else {
            return Ok(());
        };
        edit(&mut self.worlds[i]);
        self.save(&self.worlds[i])
    }

    fn save(&self, summary: &WorldSummary) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(summary)?;
        // Eternal: rewritten at every open, so through a temp file.
        eternal_core::util::write_atomic(
            &self.saves_dir.join(&summary.folder).join(SIDECAR),
            json.as_bytes(),
        )
    }
}

/// Vanilla `SharedConstants.ILLEGAL_FILE_CHARACTERS`, plus the second pass
/// `FileUtil::sanitizeName` makes over `[./"]`.
const ILLEGAL: &[char] = &[
    '/', '\n', '\r', '\t', '\0', '\x0c', '`', '?', '*', '\\', '<', '>', '|', '"', ':', '.',
];

fn sanitize_name(name: &str) -> String {
    name.chars()
        .map(|c| if ILLEGAL.contains(&c) { '_' } else { c })
        .collect()
}

/// Names Windows refuses. Vanilla also rejects anything ending in a dot, but
/// sanitising has already turned every dot into an underscore by this point.
fn is_reserved_name(name: &str) -> bool {
    const RESERVED: &[&str] = &["COM", "CLOCK$", "CON", "PRN", "AUX", "NUL"];
    if RESERVED.iter().any(|r| name.eq_ignore_ascii_case(r)) {
        return true;
    }
    let Some((stem, digit)) = name.split_at_checked(3) else {
        return false;
    };
    matches!(digit.as_bytes(), [b'1'..=b'9'])
        && (stem.eq_ignore_ascii_case("COM") || stem.eq_ignore_ascii_case("LPT"))
}

fn split_counter(name: &str) -> Option<(String, u32)> {
    let stem = name.strip_suffix(')')?;
    let (stem, digits) = stem.rsplit_once(" (")?;
    Some((stem.to_owned(), digits.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_summary_keeps_the_world_listed() {
        let dir = std::env::temp_dir().join(format!("worldlist-dmg-{}", std::process::id()));
        let world = dir.join("W");
        std::fs::create_dir_all(&world).unwrap();
        // A game mode from a newer build.
        std::fs::write(
            world.join(SIDECAR),
            r#"{"name":"My World","game_mode":"adventure","hardcore":true}"#,
        )
        .unwrap();
        let summary = read_summary(&world, "W").unwrap();
        assert_eq!(summary.name, "My World");
        assert!(summary.hardcore);
        assert_eq!(summary.game_mode, GameMode::Survival);
        // Cut short to nothing.
        std::fs::write(world.join(SIDECAR), "").unwrap();
        assert_eq!(read_summary(&world, "W").unwrap().name, "W");
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn summary(name: &str, folder: &str, last_played: u64) -> WorldSummary {
        WorldSummary {
            name: name.to_owned(),
            folder: folder.to_owned(),
            last_played,
            opts: WorldGenOptions::default(),
            server_plugins: Vec::new(),
            game_mode: GameMode::Survival,
            hardcore: false,
            allow_commands: false,
            difficulty: Difficulty::Normal,
            seed: String::new(),
            version: "26.2".to_owned(),
            incompatible: false,
            extra: serde_json::Map::new(),
        }
    }

    /// A saves directory that cleans itself up, so a failing assert doesn't
    /// leave one behind.
    struct TempSaves(PathBuf);

    impl TempSaves {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "pomme-worlds-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl std::ops::Deref for TempSaves {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempSaves {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn server_plugins_round_trip_and_old_sidecars_have_none() {
        let mut world = summary("A", "a", 1);
        // Nothing to store: the key stays out of the sidecar.
        assert!(
            !serde_json::to_string(&world)
                .unwrap()
                .contains("server_plugins")
        );
        world.server_plugins = vec![eternal_server_plugin_api::manifest::PluginRef {
            id: "tectonic".into(),
            version: "0.1.0".into(),
        }];
        let json = serde_json::to_string(&world).unwrap();
        let back: WorldSummary = serde_json::from_str(&json).unwrap();
        assert_eq!(back.server_plugins, world.server_plugins);
        // A sidecar from before server plugins reads as none.
        let old = json.replace(
            r#","server_plugins":[{"id":"tectonic","version":"0.1.0"}]"#,
            "",
        );
        assert!(!old.contains("tectonic"));
        let old: WorldSummary = serde_json::from_str(&old).unwrap();
        assert!(old.server_plugins.is_empty());
    }

    #[test]
    fn reads_a_26_4_worlds_seed() {
        use std::io::Write as _;
        let world = std::env::temp_dir().join(format!("eternal-seed-{}", std::process::id()));
        let data = world.join("data/minecraft");
        std::fs::create_dir_all(&data).unwrap();
        // The root compound, `data` in it, and `seed` there, as a 26.4
        // server writes it.
        let mut nbt = vec![0x0a, 0, 0, 0x0a, 0, 4];
        nbt.extend_from_slice(b"data");
        nbt.extend_from_slice(&[0x04, 0, 4]);
        nbt.extend_from_slice(b"seed");
        nbt.extend_from_slice(&1_232_778_306_233_204_855_i64.to_be_bytes());
        nbt.extend_from_slice(&[0, 0]);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&nbt).unwrap();
        std::fs::write(data.join("world_gen_settings.dat"), gz.finish().unwrap()).unwrap();
        assert_eq!(saved_seed(&world), Some(1_232_778_306_233_204_855));
        assert_eq!(saved_seed(&world.join("missing")), None);
        let _ = std::fs::remove_dir_all(&world);
    }

    #[test]
    fn parses_seeds_like_vanilla() {
        assert_eq!(parse_seed(""), None);
        assert_eq!(parse_seed("   "), None);
        assert_eq!(parse_seed(" 42 "), Some(42));
        assert_eq!(parse_seed("-5"), Some(-5));
        // Not a decimal long, so Java's string hash: 'a' * 31 + 'b'.
        assert_eq!(parse_seed("ab"), Some(3105));
        // A character outside the basic plane hashes as its two UTF-16 units.
        assert_eq!(parse_seed("\u{1D11E}"), Some(1_772_394));
        // Too large for an i64, so it hashes rather than saturating.
        assert_eq!(parse_seed("99999999999999999999"), Some(1_260_560_192));
    }

    #[test]
    fn sanitizes_illegal_characters() {
        for (input, expected) in [
            ("a/b", "a_b"),
            ("a.b", "a_b"),
            ("a:b*c?d", "a_b_c_d"),
            ("a\"b", "a_b"),
            ("plain name", "plain name"),
            ("café", "café"),
        ] {
            assert_eq!(sanitize_name(input), expected, "{input}");
        }
    }

    #[test]
    fn detects_reserved_windows_names() {
        for name in ["CON", "con", "NUL", "COM", "COM1", "lpt9", "CLOCK$", "aux"] {
            assert!(is_reserved_name(name), "{name}");
        }
        for name in ["CONS", "LPT", "COM0", "LPT10", "World"] {
            assert!(!is_reserved_name(name), "{name}");
        }
    }

    #[test]
    fn deduplicates_folder_names() {
        let dir = TempSaves::new();
        let list = WorldList::scan(&dir);

        assert_eq!(list.available_folder_name("New World"), "New World");
        std::fs::create_dir_all(dir.join("New World")).unwrap();
        assert_eq!(list.available_folder_name("New World"), "New World (1)");
        std::fs::create_dir_all(dir.join("New World (1)")).unwrap();
        assert_eq!(list.available_folder_name("New World"), "New World (2)");
        // An existing counter resumes rather than nesting.
        assert_eq!(list.available_folder_name("New World (1)"), "New World (2)");

        assert_eq!(list.available_folder_name("   "), "New World (2)");
        assert_eq!(list.available_folder_name("CON"), "_CON_");
        assert_eq!(list.available_folder_name("a/b"), "a_b");
    }

    #[test]
    fn round_trips_through_disk_preserving_unknown_fields() {
        let dir = TempSaves::new();
        let mut list = WorldList::scan(&dir);

        let mut world = summary("My World", "My World", 0);
        world
            .extra
            .insert("launcher_note".into(), serde_json::json!("keep me"));
        list.create(world).unwrap();

        let reloaded = WorldList::scan(&dir);
        let world = reloaded.get("My World").expect("world should load");
        assert_eq!(world.name, "My World");
        assert_eq!(world.folder, "My World");
        assert_eq!(world.extra["launcher_note"], serde_json::json!("keep me"));
    }

    #[test]
    fn rename_leaves_the_folder_alone() {
        let dir = TempSaves::new();
        let mut list = WorldList::scan(&dir);
        list.create(summary("Before", "Before", 0)).unwrap();

        list.rename("Before", "  After  ").unwrap();

        let reloaded = WorldList::scan(&dir);
        let world = reloaded.get("Before").expect("folder should be unchanged");
        assert_eq!(world.name, "After", "name is trimmed and rewritten");
    }

    #[test]
    fn get_or_load_reads_an_unscanned_save() {
        let dir = TempSaves::new();
        WorldList::scan(&dir)
            .create(summary("Quick", "Quick", 5))
            .unwrap();

        // Vanilla quick-play: the menu's list is empty until the world list
        // screen opens.
        let mut list = WorldList::empty(&dir);
        assert_eq!(list.get_or_load("Quick").unwrap().name, "Quick");
        assert!(list.get("Quick").is_some(), "kept for touch_last_played");
        assert!(list.get_or_load("Missing").is_none());
        assert!(list.get_or_load("../Quick").is_none());
        assert!(list.get_or_load("..").is_none());
    }

    #[test]
    fn sorts_by_last_played_then_folder() {
        let dir = TempSaves::new();
        let mut list = WorldList::scan(&dir);
        for (name, played) in [("b", 10), ("a", 10), ("recent", 99)] {
            list.create(summary(name, name, played)).unwrap();
        }

        let folders: Vec<_> = WorldList::scan(&dir)
            .worlds
            .iter()
            .map(|w| w.folder.clone())
            .collect();
        assert_eq!(folders, ["recent", "a", "b"]);
    }

    #[test]
    fn delete_removes_the_directory() {
        let dir = TempSaves::new();
        let mut list = WorldList::scan(&dir);
        list.create(summary("Doomed", "Doomed", 0)).unwrap();

        list.delete("Doomed").unwrap();

        assert!(!dir.join("Doomed").exists());
        assert!(WorldList::scan(&dir).worlds.is_empty());
        // The files go on a thread of their own.
        let gone = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            std::fs::read_dir(&*dir).unwrap().next().is_none()
        });
        assert!(gone, "the renamed folder was removed");
    }
}
