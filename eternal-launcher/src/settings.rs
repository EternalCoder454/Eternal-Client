//! What the launcher remembers between runs (`launcher.json`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The account Play signs in as, by uuid.
    pub account: Option<String>,
    /// Closes the launcher once the game has started, instead of hiding it
    /// until the game exits.
    pub close_on_play: bool,
    /// Shows the game's log while it runs, instead of hiding the launcher.
    pub show_log: bool,
}

fn path() -> std::path::PathBuf {
    crate::game::root().join("launcher.json")
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(crate::game::root());
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path(), json);
        }
    }
}
