//! A world's server: `eternal-server.json` in the world folder (kind,
//! version, Java arguments, server-side add-ons), and the server folder
//! beside the save (`<world>/.server/`) holding `server.properties`,
//! `mods/` or `plugins/`, `config/` and the server's own files.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ServerKind;

/// The game version SteelMC speaks.
pub const STEEL_VERSION: &str = "26.4";

/// Java arguments a new world starts with: G1 tuned for a game server's
/// many short-lived objects (shorter, steadier pauses); the widely used
/// set from Paper's docs ("Aikar's flags"), checked on Java 25.
pub const DEFAULT_JAVA_ARGS: &str = "-Xms1G -Xmx4G -XX:+UseG1GC -XX:+ParallelRefProcEnabled \
-XX:MaxGCPauseMillis=200 -XX:+UnlockExperimentalVMOptions -XX:+DisableExplicitGC \
-XX:G1NewSizePercent=30 -XX:G1MaxNewSizePercent=40 -XX:G1HeapRegionSize=8M \
-XX:G1ReservePercent=20 -XX:G1HeapWastePercent=5 -XX:G1MixedGCCountTarget=4 \
-XX:InitiatingHeapOccupancyPercent=15 -XX:G1MixedGCLiveThresholdPercent=90 \
-XX:G1RSetUpdatingPauseTimePercent=5 -XX:SurvivorRatio=32 -XX:+PerfDisableSharedMem \
-XX:MaxTenuringThreshold=1";

/// The Java arguments worlds were made with before; a world still on them
/// moves to [`DEFAULT_JAVA_ARGS`], one the player edited keeps theirs.
const OLD_DEFAULT_JAVA_ARGS: &str = "-Xms1G -Xmx4G -XX:+UseG1GC";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldServer {
    pub kind: ServerKind,
    /// The game version, `26.4`; `latest` for Pumpkin.
    pub version: String,
    /// Passed to `java` before `-jar` (Fabric, Paper).
    pub java_args: String,
    /// Server-side add-ons installed from Modrinth.
    pub addons: Vec<Addon>,
    /// Eternal: the first two default add-ons (Fabric API and spark) were
    /// put in, from before [`Self::defaults_given`] (older files).
    #[serde(default)]
    pub defaults_installed: bool,
    /// Eternal: the default add-ons ([`crate::addons::DEFAULTS`]) this world
    /// was given once, by project id: put in, or skipped for having no build
    /// for its version. One removed later stays removed, and a default added
    /// to the list later reaches existing worlds.
    #[serde(default)]
    pub defaults_given: Vec<String>,
}

impl Default for WorldServer {
    fn default() -> Self {
        Self {
            kind: ServerKind::Fabric,
            version: STEEL_VERSION.to_owned(),
            java_args: DEFAULT_JAVA_ARGS.to_owned(),
            addons: Vec::new(),
            defaults_installed: false,
            defaults_given: Vec::new(),
        }
    }
}

/// A Modrinth add-on in the server's `mods/` or `plugins/`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Addon {
    pub project_id: String,
    pub version_id: String,
    pub title: String,
    pub file_name: String,
}

pub const FILE: &str = "eternal-server.json";

impl WorldServer {
    /// The world's settings; a world made before this existed ran SteelMC.
    pub fn load(world_dir: &Path) -> Self {
        match std::fs::read(world_dir.join(FILE)) {
            Ok(bytes) => {
                let mut world: Self = serde_json::from_slice(&bytes).unwrap_or_default();
                if world.java_args.trim() == OLD_DEFAULT_JAVA_ARGS {
                    world.java_args = DEFAULT_JAVA_ARGS.to_owned();
                }
                world
            }
            Err(_) => Self {
                kind: ServerKind::Steel,
                ..Self::default()
            },
        }
    }

    pub fn save(&self, world_dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(world_dir.join(FILE), text).map_err(|e| format!("{FILE}: {e}"))
    }

    /// The Java arguments, split on spaces (quotes keep a value together).
    pub fn java_arg_list(&self) -> Vec<String> {
        split_args(&self.java_args)
    }

    /// Records `addon`, replacing an older file of the same project.
    pub fn add(&mut self, addon: Addon) {
        self.addons.retain(|a| a.project_id != addon.project_id);
        self.addons.push(addon);
    }
}

/// `<world>/.server/`.
pub fn server_dir(world_dir: &Path) -> PathBuf {
    world_dir.join(".server")
}

/// The text files a player may edit in game: `server.properties` and
/// everything under `config/` (and Paper's own `*.yml`).
pub fn editable_files(world_dir: &Path) -> Vec<PathBuf> {
    let dir = server_dir(world_dir);
    let mut out = Vec::new();
    let props = dir.join("server.properties");
    if props.is_file() {
        out.push(props);
    }
    for name in [
        "bukkit.yml",
        "spigot.yml",
        "paper-global.yml",
        "paper-world-defaults.yml",
    ] {
        for p in [dir.join(name), dir.join("config").join(name)] {
            if p.is_file() && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    walk_text(&dir.join("config"), &mut out, 0);
    out.dedup();
    out
}

fn walk_text(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() && depth < 4 {
            walk_text(&p, out, depth + 1);
        } else if p.extension().is_some_and(|e| {
            matches!(
                e.to_str(),
                Some(
                    "toml"
                        | "json"
                        | "json5"
                        | "yml"
                        | "yaml"
                        | "properties"
                        | "cfg"
                        | "conf"
                        | "txt"
                )
            )
        }) && !out.contains(&p)
        {
            out.push(p);
        }
    }
}

/// Splits on whitespace, keeping `"quoted values"` whole.
pub fn split_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_worlds_ran_steel_and_new_ones_default_to_fabric() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(WorldServer::load(dir.path()).kind, ServerKind::Steel);
        let mut w = WorldServer::default();
        assert_eq!(w.kind, ServerKind::Fabric);
        w.add(Addon {
            project_id: "p".into(),
            version_id: "1".into(),
            title: "T".into(),
            file_name: "a.jar".into(),
        });
        w.add(Addon {
            project_id: "p".into(),
            version_id: "2".into(),
            title: "T".into(),
            file_name: "b.jar".into(),
        });
        w.save(dir.path()).unwrap();
        let back = WorldServer::load(dir.path());
        assert_eq!(back.addons.len(), 1);
        assert_eq!(back.addons[0].version_id, "2");
    }

    #[test]
    fn splits_java_arguments() {
        assert_eq!(
            split_args(r#"-Xmx4G  -Dname="a b" -XX:+UseG1GC"#),
            ["-Xmx4G", "-Dname=a b", "-XX:+UseG1GC"]
        );
        assert!(split_args("   ").is_empty());
    }

    #[test]
    fn lists_editable_configs() {
        let dir = tempfile::tempdir().unwrap();
        let s = server_dir(dir.path());
        std::fs::create_dir_all(s.join("config/sub")).unwrap();
        std::fs::write(s.join("server.properties"), "").unwrap();
        std::fs::write(s.join("config/a.toml"), "").unwrap();
        std::fs::write(s.join("config/sub/b.json"), "").unwrap();
        std::fs::write(s.join("config/c.bin"), "").unwrap();
        let files = editable_files(dir.path());
        let names: Vec<_> = files
            .iter()
            .map(|p| p.strip_prefix(&s).unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            ["server.properties", "config/a.toml", "config/sub/b.json"]
        );
    }
}
