//! Eternal: posts our presence to the friends service, as vanilla's
//! `PresenceHandler.tick` does, honouring Online Options > Visibility.

use super::*;
use crate::online::{Activity, presence_status};

impl MainMenu {
    /// Called every frame with what the player is doing. Posts the status
    /// when it changed or is due again; signed out, and with the made-up
    /// friends the in-game tests use, it only records the status.
    pub fn tick_presence(&mut self, activity: Activity) {
        let status = presence_status(self.presence_sharing, activity);
        crate::online::set_posted_status(status);
        if !self.presence_poster.due(status, std::time::Instant::now()) {
            return;
        }
        let Some(token) = self.access_token.clone() else {
            return;
        };
        #[cfg(feature = "test-harness")]
        if crate::ui::friends::fake::kind(&token).is_some() {
            return;
        }
        crate::ui::friends::post_presence(&self.rt, token, status);
    }
}

impl MainMenu {
    /// The pause menu's and the Friends key's way in.
    pub fn open_friends_in_game(&mut self, key_bindings: &KeyBindings) {
        self.server_render_distance = 0;
        self.open_friends(key_bindings);
    }
}
