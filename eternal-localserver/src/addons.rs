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
