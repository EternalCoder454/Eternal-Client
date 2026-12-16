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

/// Eternal: what a new Fabric world's server comes with, as Modrinth
/// project id and title: spark (the profiler, `/spark`) and the Fabric API
/// it needs.
pub const DEFAULTS: [(&str, &str); 2] = [("P7dR8mSH", "Fabric API"), ("l6YH9Als", "spark")];

/// Eternal: installs [`DEFAULTS`] the first time a Fabric world's server
/// starts, recording that in `world` (saved by the caller) once all went
/// in. One that failed (offline, or no build for this version) is tried
/// again at the next start; the rest stay.
pub fn install_defaults(
    world: &mut WorldServer,
    world_dir: &Path,
    progress: &Arc<Progress>,
) -> Vec<String> {
    if world.defaults_installed || world.kind != ServerKind::Fabric {
        return Vec::new();
    }
    let mut failed = Vec::new();
    for (project_id, title) in DEFAULTS {
        if world.addons.iter().any(|a| a.project_id == project_id) {
            continue;
        }
        if let Err(e) = install(world, world_dir, project_id, title, progress) {
            failed.push(format!("{title}: {e}"));
        }
    }
    world.defaults_installed = failed.is_empty();
    failed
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
        let dir = std::env::temp_dir().join("eternal-defaults-test");
        let progress = Arc::new(Progress::default());
        for kind in [ServerKind::Paper, ServerKind::Steel] {
            let mut world = WorldServer {
                kind,
                ..WorldServer::default()
            };
            assert!(install_defaults(&mut world, &dir, &progress).is_empty());
            assert!(world.addons.is_empty() && !world.defaults_installed);
        }
        // Once in, never again, even with one removed since.
        let mut world = WorldServer {
            kind: ServerKind::Fabric,
            defaults_installed: true,
            ..WorldServer::default()
        };
        assert!(install_defaults(&mut world, &dir, &progress).is_empty());
        assert!(world.addons.is_empty());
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
