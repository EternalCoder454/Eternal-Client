//! Eternal: pinned servers and the Multiplayer list's search filter.
//!
//! Pins live in `eternal_server_pins.json` beside the options, never in the
//! server list file, so vanilla and other launchers read that file as they
//! always did. A pin is keyed by a server's name and address, so it follows
//! an entry through reordering and is dropped with it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ui::server_list::ServerEntry;

const FILE: &str = "eternal_server_pins.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinKey {
    pub name: String,
    pub address: String,
}

impl PinKey {
    fn of(entry: &ServerEntry) -> Self {
        Self {
            name: entry.name.clone(),
            address: entry.address.clone(),
        }
    }

    fn is(&self, entry: &ServerEntry) -> bool {
        self.name == entry.name && self.address == entry.address
    }
}

/// The pinned servers, in the order they were pinned (or moved to).
pub struct ServerPins {
    pins: Vec<PinKey>,
    path: PathBuf,
}

impl ServerPins {
    pub fn load(game_dir: &Path) -> Self {
        eternal_client_services::disk_writer::flush();
        let path = game_dir.join(FILE);
        let pins = crate::ui::server_list::read_json_or_keep(&path, "The pinned servers")
            .unwrap_or_default();
        Self { pins, path }
    }

    fn save(&self) {
        match serde_json::to_string_pretty(&self.pins) {
            Ok(json) => eternal_client_services::disk_writer::write(
                self.path.clone(),
                json.into_bytes(),
                "the pinned servers",
            ),
            Err(e) => tracing::warn!("Failed to save pinned servers: {e}"),
        }
    }

    pub fn is_pinned(&self, entry: &ServerEntry) -> bool {
        self.pins.iter().any(|p| p.is(entry))
    }

    /// Pins the server at the end of the pinned group, or unpins it.
    pub fn toggle(&mut self, entry: &ServerEntry) {
        match self.pins.iter().position(|p| p.is(entry)) {
            Some(i) => {
                self.pins.remove(i);
            }
            None => self.pins.push(PinKey::of(entry)),
        }
        self.save();
    }

    /// An edited server keeps its place among the pins.
    pub fn rename(&mut self, old: &ServerEntry, new: &ServerEntry) {
        if let Some(pin) = self.pins.iter_mut().find(|p| p.is(old)) {
            *pin = PinKey::of(new);
            self.save();
        }
    }

    /// A deleted server loses its pin.
    pub fn remove(&mut self, entry: &ServerEntry) {
        let before = self.pins.len();
        self.pins.retain(|p| !p.is(entry));
        if self.pins.len() != before {
            self.save();
        }
    }

    /// Swaps two pinned servers' places in the pinned group.
    pub fn swap(&mut self, a: &ServerEntry, b: &ServerEntry) {
        let (Some(i), Some(j)) = (
            self.pins.iter().position(|p| p.is(a)),
            self.pins.iter().position(|p| p.is(b)),
        ) else {
            return;
        };
        self.pins.swap(i, j);
        self.save();
    }

    /// Indices into `servers` of the rows to show: the pinned servers in pin
    /// order, then the rest in list order, keeping those whose name or
    /// address contains `filter` (any case).
    pub fn display_order(&self, servers: &[ServerEntry], filter: &str) -> Vec<usize> {
        let filter = filter.to_lowercase();
        let matches = |s: &ServerEntry| {
            filter.is_empty()
                || s.name.to_lowercase().contains(&filter)
                || s.address.to_lowercase().contains(&filter)
        };
        let mut taken = vec![false; servers.len()];
        let mut order = Vec::with_capacity(servers.len());
        for pin in &self.pins {
            if let Some(i) = (0..servers.len()).find(|&i| !taken[i] && pin.is(&servers[i])) {
                taken[i] = true;
                if matches(&servers[i]) {
                    order.push(i);
                }
            }
        }
        order.extend((0..servers.len()).filter(|&i| !taken[i] && matches(&servers[i])));
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, address: &str) -> ServerEntry {
        ServerEntry {
            name: name.into(),
            address: address.into(),
            protocol: None,
            accept_textures: None,
            accepted_code_of_conduct: None,
            extra: Default::default(),
        }
    }

    fn list() -> Vec<ServerEntry> {
        vec![
            entry("Alpha", "alpha.example.com"),
            entry("Bravo", "play.bravo.net"),
            entry("Charlie", "10.0.0.3:25566"),
            entry("Delta", "delta.example.com"),
        ]
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pomme-pins-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_damaged_pins_file_is_kept_before_it_is_saved_over() {
        let dir = scratch("damaged");
        let file = dir.join(FILE);
        std::fs::write(&file, b"[{\"name\": \"Alpha\", \"addr").unwrap();
        let pins = ServerPins::load(&dir);
        assert!(pins.pins.is_empty());
        let kept = dir.join(format!("{FILE}.unreadable"));
        assert_eq!(
            std::fs::read(&kept).unwrap(),
            b"[{\"name\": \"Alpha\", \"addr"
        );
        // A BOM is not damage.
        std::fs::remove_file(&kept).unwrap();
        std::fs::write(&file, b"\xef\xbb\xbf[]").unwrap();
        ServerPins::load(&dir);
        assert!(!kept.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_filter_maps_rows_back_to_real_indices_by_name_or_address() {
        let pins = ServerPins {
            pins: vec![],
            path: PathBuf::new(),
        };
        let servers = list();
        assert_eq!(pins.display_order(&servers, ""), vec![0, 1, 2, 3]);
        // Case-insensitive, on the address.
        assert_eq!(pins.display_order(&servers, "EXAMPLE"), vec![0, 3]);
        // On the name.
        assert_eq!(pins.display_order(&servers, "brav"), vec![1]);
        assert_eq!(pins.display_order(&servers, "25566"), vec![2]);
        assert!(pins.display_order(&servers, "zzz").is_empty());
    }

    #[test]
    fn pinned_servers_come_first_in_pin_order_and_the_filter_keeps_that() {
        let servers = list();
        let mut pins = ServerPins {
            pins: vec![],
            path: scratch("order").join(FILE),
        };
        pins.toggle(&servers[3]);
        pins.toggle(&servers[1]);
        assert_eq!(pins.display_order(&servers, ""), vec![3, 1, 0, 2]);
        assert_eq!(pins.display_order(&servers, "example"), vec![3, 0]);
        pins.swap(&servers[3], &servers[1]);
        assert_eq!(pins.display_order(&servers, ""), vec![1, 3, 0, 2]);
        pins.toggle(&servers[3]);
        assert_eq!(pins.display_order(&servers, ""), vec![1, 0, 2, 3]);
    }

    #[test]
    fn pins_persist_survive_an_edit_and_go_with_a_delete() {
        let dir = scratch("persist");
        let servers = list();
        let mut pins = ServerPins::load(&dir);
        pins.toggle(&servers[2]);
        pins.toggle(&servers[0]);
        eternal_client_services::disk_writer::flush();

        let mut pins = ServerPins::load(&dir);
        assert_eq!(pins.display_order(&servers, ""), vec![2, 0, 1, 3]);

        // Editing the name and address keeps the place.
        let edited = entry("Charlie 2", "charlie.example.org");
        pins.rename(&servers[2], &edited);
        let mut after = servers.clone();
        after[2] = edited;
        assert_eq!(pins.display_order(&after, ""), vec![2, 0, 1, 3]);
        eternal_client_services::disk_writer::flush();
        let pins2 = ServerPins::load(&dir);
        assert_eq!(pins2.display_order(&after, ""), vec![2, 0, 1, 3]);

        // Deleting drops the pin, even if the same server comes back.
        pins.remove(&after[2]);
        assert!(!pins.is_pinned(&after[2]));
        assert_eq!(pins.display_order(&after, ""), vec![0, 1, 2, 3]);
        eternal_client_services::disk_writer::flush();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
