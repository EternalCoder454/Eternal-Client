//! The manifest next to a server plugin's library, and finding installed
//! plugins. Host side only (the `host` feature): the game and its tests read
//! these, a plugin does not.
//!
//! A plugin is a folder `server_plugins/<id>/` holding `plugin.json` and the
//! library:
//!
//! ```json
//! { "id": "tectonic", "name": "Tectonic", "version": "0.1.0",
//!   "description": "Taller mountains, deeper oceans." }
//! ```
//!
//! The library is `lib<id>.so`, `<id>.dll` or `lib<id>.dylib` (dashes in the
//! id become underscores for the Rust-style names); `library` names another
//! file in the folder.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The manifest's file name.
pub const MANIFEST_FILE: &str = "plugin.json";

/// What `plugin.json` says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Lowercase letters, digits, `-` and `_`. Also the folder name.
    pub id: String,
    /// What the Create World list shows.
    pub name: String,
    /// What the world stores, to notice a changed plugin.
    pub version: String,
    /// One or two sentences for the list.
    #[serde(default)]
    pub description: String,
    /// A library file in the folder, when the default name is not it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<String>,
}

/// A plugin found on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The manifest.
    pub manifest: Manifest,
    /// The library to load.
    pub library: PathBuf,
}

/// A plugin a world was made with: what its sidecar stores.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRef {
    /// The plugin's id.
    pub id: String,
    /// Its version when the world was created.
    pub version: String,
}

/// Why a manifest is not usable.
#[derive(Debug, PartialEq, Eq)]
pub struct ManifestError(pub String);

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Manifest {
    /// Parses and checks a manifest.
    ///
    /// # Errors
    ///
    /// When the JSON is bad, or the id or a field is not acceptable.
    pub fn parse(json: &str) -> Result<Self, ManifestError> {
        let manifest: Self =
            serde_json::from_str(json).map_err(|e| ManifestError(format!("bad manifest: {e}")))?;
        manifest.check()?;
        Ok(manifest)
    }

    fn check(&self) -> Result<(), ManifestError> {
        let id_ok = !self.id.is_empty()
            && self.id.len() <= 64
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if !id_ok {
            return Err(ManifestError(format!(
                "plugin id {:?} must be lowercase letters, digits, - and _",
                self.id
            )));
        }
        if self.name.trim().is_empty() || self.version.trim().is_empty() {
            return Err(ManifestError(format!(
                "plugin {} needs a name and version",
                self.id
            )));
        }
        if let Some(lib) = &self.library
            && (lib.contains('/') || lib.contains('\\') || lib.contains(".."))
        {
            return Err(ManifestError(format!(
                "plugin {}: library must be a file name",
                self.id
            )));
        }
        Ok(())
    }

    /// The library's file name on this platform.
    #[must_use]
    pub fn library_file(&self) -> String {
        if let Some(lib) = &self.library {
            return lib.clone();
        }
        let stem = self.id.replace('-', "_");
        if cfg!(windows) {
            format!("{stem}.dll")
        } else if cfg!(target_os = "macos") {
            format!("lib{stem}.dylib")
        } else {
            format!("lib{stem}.so")
        }
    }

    /// This plugin as a world stores it.
    #[must_use]
    pub fn reference(&self) -> PluginRef {
        PluginRef {
            id: self.id.clone(),
            version: self.version.clone(),
        }
    }
}

/// Every usable plugin under `dir`, sorted by name. A folder without a good
/// manifest and library is skipped.
#[must_use]
pub fn discover(dir: &Path) -> Vec<Installed> {
    let mut found: Vec<Installed> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let folder = entry.path();
            let json = std::fs::read_to_string(folder.join(MANIFEST_FILE)).ok()?;
            let manifest = Manifest::parse(&json).ok()?;
            // The id is the folder name, so two plugins cannot share one.
            if entry.file_name().to_str()? != manifest.id {
                return None;
            }
            let library = folder.join(manifest.library_file());
            library.is_file().then_some(Installed { manifest, library })
        })
        .collect();
    found.sort_by(|a, b| {
        a.manifest
            .name
            .to_lowercase()
            .cmp(&b.manifest.name.to_lowercase())
            .then_with(|| a.manifest.id.cmp(&b.manifest.id))
    });
    found
}

/// How a world's plugins stand against what is installed.
#[derive(Debug, PartialEq, Eq)]
pub struct Resolution {
    /// The libraries to load, in the world's order.
    pub found: Vec<Installed>,
    /// Plugins the world needs that are not installed.
    pub missing: Vec<PluginRef>,
    /// Installed, but another version than the world was made with:
    /// `(wanted, installed version)`.
    pub changed: Vec<(PluginRef, String)>,
}

/// Matches a world's plugin list against `installed`.
#[must_use]
pub fn resolve(wanted: &[PluginRef], installed: &[Installed]) -> Resolution {
    let mut out = Resolution {
        found: Vec::new(),
        missing: Vec::new(),
        changed: Vec::new(),
    };
    for want in wanted {
        match installed.iter().find(|p| p.manifest.id == want.id) {
            Some(plugin) => {
                if plugin.manifest.version != want.version {
                    out.changed
                        .push((want.clone(), plugin.manifest.version.clone()));
                }
                out.found.push(plugin.clone());
            }
            None => out.missing.push(want.clone()),
        }
    }
    out
}

impl Resolution {
    /// The text a world shows when it cannot open, or `None` when nothing
    /// is missing.
    #[must_use]
    pub fn missing_message(&self) -> Option<String> {
        if self.missing.is_empty() {
            return None;
        }
        let list = self
            .missing
            .iter()
            .map(|p| format!("{} {}", p.id, p.version))
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!(
            "This world was made with server plugins that are not installed: {list}.\n\
             Put them in the server_plugins folder, or the terrain would generate differently."
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(id: &str, version: &str) -> Manifest {
        Manifest {
            id: id.into(),
            name: id.to_uppercase(),
            version: version.into(),
            description: String::new(),
            library: None,
        }
    }

    #[test]
    fn parses_and_defaults() {
        let m = Manifest::parse(r#"{"id":"my-mod","name":"My","version":"1.2"}"#).unwrap();
        assert_eq!(m.description, "");
        assert!(m.library_file().contains("my_mod"));
    }

    #[test]
    fn rejects_bad_ids_and_paths() {
        assert!(Manifest::parse(r#"{"id":"Bad Id","name":"x","version":"1"}"#).is_err());
        assert!(Manifest::parse(r#"{"id":"","name":"x","version":"1"}"#).is_err());
        assert!(Manifest::parse(r#"{"id":"a","name":"","version":"1"}"#).is_err());
        assert!(
            Manifest::parse(r#"{"id":"a","name":"x","version":"1","library":"../evil.so"}"#)
                .is_err()
        );
        assert!(Manifest::parse("not json").is_err());
    }

    #[test]
    fn resolve_reports_missing_and_changed() {
        let installed = vec![Installed {
            manifest: manifest("a", "2"),
            library: PathBuf::from("a.so"),
        }];
        let wanted = [
            PluginRef {
                id: "a".into(),
                version: "1".into(),
            },
            PluginRef {
                id: "gone".into(),
                version: "1".into(),
            },
        ];
        let r = resolve(&wanted, &installed);
        assert_eq!(r.found.len(), 1);
        assert_eq!(r.missing.len(), 1);
        assert_eq!(r.changed[0].1, "2");
        assert!(r.missing_message().unwrap().contains("gone 1"));
        assert!(
            resolve(&wanted[..1], &installed)
                .missing_message()
                .is_none()
        );
    }

    #[test]
    fn discover_needs_manifest_library_and_matching_folder() {
        let root = std::env::temp_dir().join(format!("esp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let good = manifest("good", "1");
        for (folder, m, lib) in [
            ("good", &good, true),
            ("wrongfolder", &good, true),
            ("nolib", &manifest("nolib", "1"), false),
        ] {
            let dir = root.join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(MANIFEST_FILE), serde_json::to_string(m).unwrap()).unwrap();
            if lib {
                std::fs::write(dir.join(m.library_file()), b"x").unwrap();
            }
        }
        let found = discover(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].manifest.id, "good");
        let _ = std::fs::remove_dir_all(&root);
    }
}
