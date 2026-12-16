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
    if let Some(old) = world.addons.iter().find(|a| a.project_id == project_id) {
        let _ = std::fs::remove_file(folder.join(&old.file_name));
    }
    let path = eternal_modrinth::install::download(file, &folder, progress)?;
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

/// Removes an add-on's file and its record.
pub fn remove(world: &mut WorldServer, world_dir: &Path, project_id: &str) {
    let folder = server_dir(world_dir).join(world.kind.addon_dir().unwrap_or("mods"));
    if let Some(a) = world.addons.iter().find(|a| a.project_id == project_id) {
        let _ = std::fs::remove_file(folder.join(&a.file_name));
    }
    world.addons.retain(|a| a.project_id != project_id);
}

#[cfg(test)]
mod tests {
    use super::*;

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
