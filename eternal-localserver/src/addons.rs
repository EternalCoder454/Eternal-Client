//! Server-side add-ons from Modrinth: Fabric mods that need nothing on the
//! client (Eternal Client runs no client mods), or Paper plugins.

use std::path::Path;
use std::sync::Arc;

use eternal_modrinth::api::{Hit, PAGE_SIZE};
use eternal_modrinth::install::Progress;

use crate::ServerKind;
use crate::world::{Addon, WorldServer, server_dir};

/// The search facets for `kind`'s add-ons on `game_version`.
pub fn facets(kind: ServerKind, game_version: &str) -> Option<String> {
    let (project_type, loader) = kind.modrinth()?;
    let mut groups = vec![
        vec![format!("project_type:{project_type}")],
        vec![format!("categories:{loader}")],
        vec![format!("versions:{game_version}")],
    ];
    if kind == ServerKind::Fabric {
        // Runs on the server, and a vanilla client can join without it.
        groups.push(vec![
            "server_side:required".into(),
            "server_side:optional".into(),
        ]);
        groups.push(vec![
            "client_side:optional".into(),
            "client_side:unsupported".into(),
        ]);
    }
    serde_json::to_string(&groups).ok()
}

/// One page of `kind`'s add-ons matching `text`.
pub fn search(
    kind: ServerKind,
    game_version: &str,
    text: &str,
    offset: u32,
) -> Result<Vec<Hit>, String> {
    let facets = facets(kind, game_version).ok_or("This server takes no add-ons")?;
    let mut params = vec![
        ("facets", facets),
        ("index", "relevance".to_owned()),
        ("limit", PAGE_SIZE.to_string()),
        ("offset", offset.to_string()),
    ];
    if !text.trim().is_empty() {
        params.push(("query", text.trim().to_owned()));
    }
    eternal_modrinth::client::search_params(&params).map(|r| r.hits)
}

/// Downloads the newest version of `hit` for the world's server and records
/// it in `world` (saved by the caller).
pub fn install(
    world: &mut WorldServer,
    world_dir: &Path,
    project_id: &str,
    title: &str,
    progress: &Arc<Progress>,
) -> Result<(), String> {
    let (_, loader) = world
        .kind
        .modrinth()
        .ok_or("This server takes no add-ons")?;
    let folder = server_dir(world_dir).join(world.kind.addon_dir().unwrap_or("mods"));
    let versions = eternal_modrinth::client::versions_for(project_id, &world.version, loader)?;
    let version = versions.first().ok_or_else(|| {
        format!(
            "{title} has no version for {} {}",
            world.kind, world.version
        )
    })?;
    let file = version
        .primary_file()
        .ok_or_else(|| format!("{title} has no file"))?;
    // A replaced add-on's old file goes.
    if let Some(old) = world.addons.iter().find(|a| a.project_id == project_id)
        && let Ok(name) = eternal_modrinth::install::safe_file_name_with(&old.file_name, ".jar")
    {
        let _ = std::fs::remove_file(folder.join(name));
    }
    // Mods and plugins are jars.
    let path = eternal_modrinth::install::download_with(file, &folder, progress, ".jar")?;
    world.add(Addon {
        project_id: project_id.to_owned(),
        version_id: version.id.clone(),
        title: title.to_owned(),
        file_name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    });
    Ok(())
}

/// Eternal: what a Fabric world's server comes with, as Modrinth project
/// id and title: a bare server that runs fast. spark (the profiler,
/// `/spark`) and the Fabric API it needs; Lithium (game logic, same
/// results as vanilla), FerriteCore (memory), C2ME (chunk loading and
/// generation on all cores) and ModernFix-mVUS (startup and memory, the
/// ModernFix build for 26.x). Picked to work together; Moonrise and
/// ScalableLux are left out (Moonrise conflicts with Lithium and C2ME).
pub const DEFAULTS: [(&str, &str); 6] = [
    ("P7dR8mSH", "Fabric API"),
    ("l6YH9Als", "spark"),
    ("gvQqBUqZ", "Lithium"),
    ("uXXizFIs", "FerriteCore"),
    ("VSNURh3q", "C2ME"),
    ("TjSm1wrD", "ModernFix-mVUS"),
];

/// The first two defaults, given to worlds made before
/// [`WorldServer::defaults_given`] existed.
const FIRST_DEFAULTS: [&str; 2] = ["P7dR8mSH", "l6YH9Als"];

/// The defaults `world` hasn't been given yet (none for other servers).
pub fn pending_defaults(world: &WorldServer) -> Vec<(&'static str, &'static str)> {
    if world.kind != ServerKind::Fabric {
        return Vec::new();
    }
    DEFAULTS
        .into_iter()
        .filter(|(id, _)| {
            !world.defaults_given.iter().any(|g| g == id)
                && !(world.defaults_installed && FIRST_DEFAULTS.contains(id))
        })
        .collect()
}

/// Eternal: installs the [`pending_defaults`] of a Fabric world's server
/// when it starts, recording each in `world` (saved by the caller). One
/// with no build for this game version is recorded as given and skipped;
/// one that failed to download (offline) is tried again next start.
/// Returns what didn't go in, in words.
pub fn install_defaults(
    world: &mut WorldServer,
    world_dir: &Path,
    progress: &Arc<Progress>,
) -> Vec<String> {
    let mut notes = Vec::new();
    for (project_id, title) in pending_defaults(world) {
        if world.addons.iter().any(|a| a.project_id == project_id) {
            world.defaults_given.push(project_id.to_owned());
            continue;
        }
        match eternal_modrinth::client::versions_for(project_id, &world.version, "fabric") {
            Ok(versions) if versions.is_empty() => {
                notes.push(format!("{title}: no build for {} yet", world.version));
                world.defaults_given.push(project_id.to_owned());
            }
            Ok(_) => match install(world, world_dir, project_id, title, progress) {
                Ok(()) => world.defaults_given.push(project_id.to_owned()),
                Err(e) => notes.push(format!("{title}: {e}")),
            },
            Err(e) => notes.push(format!("{title}: {e}")),
        }
    }
    notes
}

/// Eternal: the mod ids a failed Fabric start's log blames: the mod an
/// "Incompatible mods found" entry is about (` - Mod 'Title' (id) ...`,
/// not the mods it requires) and a failed mixin's owner ("Mixin apply for
/// mod id failed").
pub fn blamed_mod_ids(log: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for line in log.lines() {
        let found = if let Some(rest) = line.split_once("- Mod '").map(|(_, r)| r) {
            rest.split_once("' (")
                .and_then(|(_, r)| r.split_once(')'))
                .map(|(id, _)| id)
        } else if let Some((_, rest)) = line.split_once("Mixin apply for mod ") {
            rest.split_whitespace().next()
        } else {
            None
        };
        if let Some(id) = found.map(str::trim).filter(|id| {
            !id.is_empty()
                && id.len() <= 64
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        }) && !ids.iter().any(|i| i == id)
        {
            ids.push(id.to_owned());
        }
    }
    ids
}

/// The Fabric mod id in an add-on jar's `fabric.mod.json`.
pub fn jar_mod_id(jar: &Path) -> Option<String> {
    let file = std::fs::File::open(jar).ok()?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file)).ok()?;
    let entry = archive.by_name("fabric.mod.json").ok()?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::Read::take(entry, 1 << 20), &mut text).ok()?;
    let json: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    Some(json.get("id")?.as_str()?.to_owned())
}

/// Eternal: after a Fabric start failed on a mod, removes the world's
/// add-ons its log blames (a default one stays given, so it isn't put back).
/// Returns their titles; empty when the log blames none of them, and the
/// failure is shown as it is.
pub fn remove_blamed(world: &mut WorldServer, world_dir: &Path, log: &str) -> Vec<String> {
    if world.kind != ServerKind::Fabric {
        return Vec::new();
    }
    let ids = blamed_mod_ids(log);
    if ids.is_empty() {
        return Vec::new();
    }
    let folder = server_dir(world_dir).join(world.kind.addon_dir().unwrap_or("mods"));
    let blamed: Vec<(String, String)> = world
        .addons
        .iter()
        .filter(|a| {
            eternal_modrinth::install::safe_file_name_with(&a.file_name, ".jar")
                .ok()
                .and_then(|name| jar_mod_id(&folder.join(name)))
                .is_some_and(|id| ids.contains(&id))
        })
        .map(|a| (a.project_id.clone(), a.title.clone()))
        .collect();
    for (project_id, _) in &blamed {
        remove(world, world_dir, project_id);
    }
    blamed.into_iter().map(|(_, title)| title).collect()
}

/// Removes an add-on's file and its record.
pub fn remove(world: &mut WorldServer, world_dir: &Path, project_id: &str) {
    let folder = server_dir(world_dir).join(world.kind.addon_dir().unwrap_or("mods"));
    // Eternal: only a plain jar name from `eternal-server.json` is deleted.
    if let Some(a) = world.addons.iter().find(|a| a.project_id == project_id)
        && let Ok(name) = eternal_modrinth::install::safe_file_name_with(&a.file_name, ".jar")
    {
        let _ = std::fs::remove_file(folder.join(name));
    }
    world.addons.retain(|a| a.project_id != project_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_start_blames_the_mod_not_what_it_needs() {
        let log = "\
[main/ERROR]: Incompatible mods found!
 - Mod 'Lithium' (lithium) 0.15.0 requires version 1.21.4 of 'Minecraft' (minecraft), but only 26.4 is present!
 - Mod 'Tweaks' (tweaks) 1.0 requires any version of 'Fabric API' (fabric-api), which is missing!
[main/ERROR]: Mixin apply for mod ferritecore failed ferritecore.mixins.json:Foo
 - Mod '$(rm -rf /)' (bad id!) 1.0";
        assert_eq!(blamed_mod_ids(log), ["lithium", "tweaks", "ferritecore"]);
        assert!(blamed_mod_ids("[Server thread/INFO]: Done (3.1s)!").is_empty());
    }

    #[test]
    fn a_blamed_add_on_is_removed_and_stays_given() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let world_dir = dir.path();
        let mods = server_dir(world_dir).join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        for (file, id) in [("lithium.jar", "lithium"), ("spark.jar", "spark")] {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(mods.join(file)).unwrap());
            zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
                .unwrap();
            write!(zip, "{{\"id\": \"{id}\"}}").unwrap();
            zip.finish().unwrap();
        }
        let mut world = WorldServer::default();
        for (project, file) in [("gvQqBUqZ", "lithium.jar"), ("l6YH9Als", "spark.jar")] {
            world.addons.push(Addon {
                project_id: project.into(),
                version_id: "v".into(),
                title: project.into(),
                file_name: file.into(),
            });
            world.defaults_given.push(project.into());
        }
        let removed = remove_blamed(
            &mut world,
            world_dir,
            " - Mod 'Lithium' (lithium) 1 requires x",
        );
        assert_eq!(removed, ["gvQqBUqZ"]);
        assert!(!mods.join("lithium.jar").exists());
        assert!(mods.join("spark.jar").exists());
        assert_eq!(world.addons.len(), 1);
        assert!(world.defaults_given.iter().any(|g| g == "gvQqBUqZ"));
        assert!(
            !pending_defaults(&world)
                .iter()
                .any(|(id, _)| *id == "gvQqBUqZ")
        );
    }

    #[test]
    fn only_fabric_worlds_get_the_defaults() {
        for kind in [ServerKind::Paper, ServerKind::Steel] {
            let world = WorldServer {
                kind,
                ..WorldServer::default()
            };
            assert!(pending_defaults(&world).is_empty());
        }
        let world = WorldServer::default();
        assert_eq!(pending_defaults(&world).len(), DEFAULTS.len());
    }

    /// Downloads the defaults from Modrinth into a temporary 26.4 world:
    /// `cargo test -p eternal-localserver -- --ignored installs_the_defaults`.
    #[test]
    #[ignore = "downloads from Modrinth"]
    fn installs_the_defaults_from_modrinth() {
        let dir = std::env::temp_dir().join(format!("eternal-defaults-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut world = WorldServer {
            version: "26.4".into(),
            defaults_installed: true,
            ..WorldServer::default()
        };
        let notes = install_defaults(&mut world, &dir, &Arc::new(Progress::default()));
        assert!(notes.is_empty(), "{notes:?}");
        assert!(pending_defaults(&world).is_empty());
        let mods = server_dir(&dir).join("mods");
        for a in &world.addons {
            assert!(mods.join(&a.file_name).is_file(), "{}", a.file_name);
        }
        assert_eq!(world.addons.len(), 4, "{:?}", world.addons);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_default_is_given_once_and_new_ones_reach_old_worlds() {
        // A world from before the list grew: Fabric API and spark went in,
        // the newer defaults are still to come.
        let old = WorldServer {
            defaults_installed: true,
            ..WorldServer::default()
        };
        let pending: Vec<_> = pending_defaults(&old)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(pending, ["gvQqBUqZ", "uXXizFIs", "VSNURh3q", "TjSm1wrD"]);
        // Given (even if removed since): never again.
        let given = WorldServer {
            defaults_given: DEFAULTS.iter().map(|(id, _)| id.to_string()).collect(),
            ..WorldServer::default()
        };
        assert!(pending_defaults(&given).is_empty());
    }

    #[test]
    fn asks_for_server_side_mods_only() {
        let f = facets(ServerKind::Fabric, "26.4").unwrap();
        assert!(f.contains("project_type:mod") && f.contains("categories:fabric"));
        assert!(f.contains("server_side:required") && f.contains("client_side:unsupported"));
        assert!(!f.contains("client_side:required"));
        let p = facets(ServerKind::Paper, "26.4").unwrap();
        assert!(p.contains("project_type:plugin") && p.contains("categories:paper"));
        assert!(facets(ServerKind::Steel, "26.4").is_none());
    }
}
