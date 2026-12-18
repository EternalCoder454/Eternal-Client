//! Eternal: per-server settings. A server remembers the shader pack, render
//! distance and distant terrain the player last used on it; joining it puts
//! them back, and leaving restores the player's usual ones. A server only
//! gets a preset once one of these is changed while on it, so a change made
//! from the title screen still reaches every server without one.
//! Vanilla has nothing like it. Saved in `eternal_server_presets.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FILE: &str = "eternal_server_presets.json";

/// The settings a server remembers.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ServerPreset {
    pub shader_pack: Option<String>,
    pub render_distance: u32,
    pub distant_terrain: u32,
}

/// Every server's preset, by address.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ServerPresets {
    servers: BTreeMap<String, ServerPreset>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

/// The server being played on: its address, the player's usual settings
/// from before joining, and what joining set.
#[derive(Debug)]
pub struct ActivePreset {
    address: String,
    pub before: ServerPreset,
    applied: ServerPreset,
}

fn key(address: &str) -> String {
    address.trim().to_ascii_lowercase()
}

impl ServerPresets {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        // Eternal: server by server, so one entry this build can't read
        // drops only itself, not every server's settings.
        let servers = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|value| match value {
                serde_json::Value::Object(mut top) => match top.remove("servers") {
                    Some(serde_json::Value::Object(servers)) => Some(servers),
                    _ => None,
                },
                _ => None,
            })
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(address, preset)| Some((address, serde_json::from_value(preset).ok()?)))
            .collect();
        Self {
            servers,
            path: Some(path),
        }
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        if eternal_client_services::disk_writer::read_only() {
            return;
        }
        match serde_json::to_vec_pretty(self) {
            // Eternal: by the writer thread through a temp file; this
            // runs on every leave, often as the game closes.
            Ok(bytes) => eternal_client_services::disk_writer::write(
                path.clone(),
                bytes,
                "per-server settings",
            ),
            Err(error) => tracing::warn!(%error, "Couldn't encode per-server settings"),
        }
    }

    pub fn get(&self, address: &str) -> Option<&ServerPreset> {
        self.servers.get(&key(address))
    }

    /// Joining `address` with `current` settings: what to apply, if the
    /// server has a preset, and the state to hand to [`Self::leave`].
    pub fn join(
        &self,
        address: &str,
        current: ServerPreset,
    ) -> (ActivePreset, Option<ServerPreset>) {
        let preset = self.get(address).cloned();
        let active = ActivePreset {
            address: key(address),
            applied: preset.clone().unwrap_or_else(|| current.clone()),
            before: current,
        };
        (active, preset)
    }

    /// Leaving with `current` settings: a change made while on the server
    /// becomes its preset. Returns the usual settings to put back.
    pub fn leave(&mut self, active: ActivePreset, current: ServerPreset) -> ServerPreset {
        if current != active.applied {
            self.servers.insert(active.address, current);
            self.save();
        }
        active.before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(pack: Option<&str>, render_distance: u32) -> ServerPreset {
        ServerPreset {
            shader_pack: pack.map(str::to_owned),
            render_distance,
            distant_terrain: 0,
        }
    }

    #[test]
    fn a_server_remembers_what_was_changed_on_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut presets = ServerPresets::load(dir.path());
        let usual = preset(Some("Pack.zip"), 12);

        // First visit: nothing to apply; leaving unchanged stores nothing.
        let (active, apply) = presets.join("Hub.example.net", usual.clone());
        assert_eq!(apply, None);
        assert_eq!(presets.leave(active, usual.clone()), usual);
        assert_eq!(presets.get("hub.example.net"), None);

        // Second visit: shaders off and 6 chunks there; leaving puts the
        // usual ones back and the server keeps its own.
        let (active, _) = presets.join("hub.example.net", usual.clone());
        let on_hub = preset(None, 6);
        assert_eq!(presets.leave(active, on_hub.clone()), usual);
        assert_eq!(presets.get("HUB.example.net"), Some(&on_hub));

        // Saved, and applied on the next join.
        let presets = ServerPresets::load(dir.path());
        let (_, apply) = presets.join("hub.example.net", usual);
        assert_eq!(apply, Some(on_hub));
    }

    #[test]
    fn leaving_a_preset_unchanged_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut presets = ServerPresets::load(dir.path());
        let usual = preset(Some("Pack.zip"), 12);
        let (active, _) = presets.join("smp", usual.clone());
        presets.leave(active, preset(None, 8));
        let (active, apply) = presets.join("smp", usual.clone());
        let applied = apply.unwrap();
        assert_eq!(presets.leave(active, applied.clone()), usual);
        assert_eq!(presets.get("smp"), Some(&applied));
    }
}
