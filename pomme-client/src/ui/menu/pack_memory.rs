// SPDX-License-Identifier: GPL-3.0-or-later
//! Eternal: the enabled resource packs, saved in the options file by location
//! id (`file/<name>`), so they stay enabled across restarts as in vanilla.

use super::MainMenu;
use crate::app::input::key_bindings::KeyBindings;

impl MainMenu {
    /// The saved enabled packs, low to high.
    pub(crate) fn saved_resource_packs(&self) -> &[String] {
        &self.saved_resource_packs
    }

    /// Saves `ids` (low to high) when they differ from what is saved.
    pub(crate) fn remember_resource_packs(&mut self, ids: Vec<String>, key_bindings: &KeyBindings) {
        if ids != self.saved_resource_packs {
            self.saved_resource_packs = ids;
            self.save_settings(key_bindings);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Settings;

    #[test]
    fn enabled_packs_round_trip_in_order() {
        let settings = Settings {
            resource_packs: vec!["file/b.zip".into(), "file/a".into()],
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let loaded: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.resource_packs, ["file/b.zip", "file/a"]);
    }

    #[test]
    fn options_from_before_keep_no_packs() {
        let mut json = serde_json::to_value(Settings::default()).unwrap();
        json.as_object_mut().unwrap().remove("resource_packs");
        let loaded: Settings = serde_json::from_value(json).unwrap();
        assert!(loaded.resource_packs.is_empty());
    }
}
