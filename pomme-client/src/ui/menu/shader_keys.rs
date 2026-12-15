//! Eternal: state behind the shader keys (reload, toggle, pack list), as
//! Iris has them. The keys act in game with no screen open; the in-game
//! phase reads this state each frame (`app/phases/shader_keys.rs`).

use std::time::Instant;

use super::{MainMenu, Screen};
use crate::app::input::key_bindings::KeyBindings;

/// What the shader keys remember between frames.
#[derive(Default)]
pub struct ShaderKeyState {
    /// The pack switched off with the toggle key. It stays selected in the
    /// options; only drawing is off, until it is switched back on, another
    /// pack is chosen, or it is reloaded.
    pub paused: Option<String>,
    /// A reload or switch-on waiting to learn whether the pack compiled: when
    /// it began, and what to say if it did.
    pub awaiting: Option<(Instant, String)>,
}

impl MainMenu {
    /// The pack to draw: the selected one, unless the toggle key paused it.
    pub fn active_shader_pack(&self) -> Option<&String> {
        let pack = self.shader_pack.as_ref()?;
        (self.shader_keys.paused.as_ref() != Some(pack)).then_some(pack)
    }

    /// Eternal: whether the selected entry is one of the built-in shaders.
    pub fn native_shader_selected(&self) -> bool {
        self.shader_pack.as_deref().is_some_and(|n| {
            crate::renderer::native_shader::settings::Style::from_entry(n).is_some()
        })
    }

    /// Opens Video Settings on its Shaders tab, where the pack is chosen.
    pub fn open_shader_packs(&mut self, key_bindings: &KeyBindings) {
        self.settings_back = Screen::Main;
        self.video_tab = super::options::video_settings::VideoTab::Shaders;
        self.set_screen(Screen::OptionsVideo, key_bindings);
    }
}
