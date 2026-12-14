//! Eternal: per-world server plugins, the client's side. The plugins live in
//! `<game dir>/server_plugins/<id>/` and only the integrated server of a world
//! that lists them ever loads one; see `eternal-server-plugin-api`. This
//! finds them for Create World, and checks a world's list when it opens.

use std::path::{Path, PathBuf};

use eternal_server_plugin_api::manifest::{self, Installed, PluginRef};

/// The folder server plugins are installed in.
pub fn server_plugins_dir(game_dir: &Path) -> PathBuf {
    game_dir.join("server_plugins")
}

/// The server plugins folder for a save folder (`<game dir>/saves/<world>`).
pub fn dir_for_save(save_dir: &Path) -> Option<PathBuf> {
    Some(server_plugins_dir(save_dir.parent()?.parent()?))
}

/// What a world's open needs from the installed plugins.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    /// The libraries to load, in the world's order.
    pub libraries: Vec<(String, PathBuf)>,
    /// Lines to log: plugins installed at another version than the world's.
    pub warnings: Vec<String>,
}

/// Checks a world's plugin list against what is installed. A missing plugin
/// is an error (the terrain would generate differently); a changed version is
/// a warning.
///
/// # Errors
///
/// The message to show when a plugin the world needs is not installed.
pub fn plan_open(wanted: &[PluginRef], installed: &[Installed]) -> Result<Plan, String> {
    let resolution = manifest::resolve(wanted, installed);
    if let Some(message) = resolution.missing_message() {
        return Err(message);
    }
    let warnings = resolution
        .changed
        .iter()
        .map(|(want, have)| {
            format!(
                "Server plugin {} is version {have}, but this world was made with {}; its new terrain may not match the old.",
                want.id, want.version
            )
        })
        .collect();
    Ok(Plan {
        libraries: resolution
            .found
            .into_iter()
            .map(|p| (p.manifest.id, p.library))
            .collect(),
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use eternal_server_plugin_api::manifest::Manifest;

    use super::*;

    fn installed(id: &str, version: &str) -> Installed {
        Installed {
            manifest: Manifest {
                id: id.into(),
                name: id.into(),
                version: version.into(),
                description: String::new(),
                library: None,
            },
            library: PathBuf::from(format!("{id}.so")),
        }
    }

    fn want(id: &str, version: &str) -> PluginRef {
        PluginRef {
            id: id.into(),
            version: version.into(),
        }
    }

    #[test]
    fn a_world_without_plugins_opens_plainly() {
        let plan = plan_open(&[], &[installed("a", "1")]).unwrap();
        assert!(plan.libraries.is_empty() && plan.warnings.is_empty());
    }

    #[test]
    fn a_missing_plugin_refuses_the_world() {
        let err = plan_open(&[want("tectonic", "0.1")], &[]).unwrap_err();
        assert!(err.contains("tectonic 0.1"), "{err}");
    }

    #[test]
    fn a_changed_version_warns_but_opens() {
        let plan = plan_open(&[want("a", "1")], &[installed("a", "2")]).unwrap();
        assert_eq!(plan.libraries.len(), 1);
        assert!(plan.warnings[0].contains("version 2"));
    }

    #[test]
    fn finds_the_folder_from_a_save() {
        assert_eq!(
            dir_for_save(Path::new("/g/saves/w")),
            Some(PathBuf::from("/g/server_plugins"))
        );
    }
}
