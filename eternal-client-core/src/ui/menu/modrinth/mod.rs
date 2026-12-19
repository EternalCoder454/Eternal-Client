// Eternal: the Modrinth browser's screens. `state.rs` holds what's fetched and
// what runs on worker threads, `browse.rs` and `project.rs` draw the two
// screens. Every request and every disk read runs through `BgLoad`; a frame
// only polls. GPL-3.0-or-later.

mod browse;
mod project;
mod state;
mod widgets;

use eternal_modrinth::api::Kind;
pub use state::ModrinthUi;

impl super::MainMenu {
    /// A button's entry into the browser for `kind`.
    pub fn open_modrinth(
        &mut self,
        kind: Kind,
        key_bindings: &eternal_input::input::key_bindings::KeyBindings,
    ) {
        self.modrinth.open(kind);
        self.modrinth_search.clear();
        self.scroll_offset = 0.0;
        self.set_screen(super::Screen::ModrinthBrowse, key_bindings);
        // Typing searches at once.
        self.focused_field = Some(0);
        self.modrinth_search.set_focused(true);
    }

    /// Where Done leads from the browser.
    fn modrinth_back_screen(&self) -> super::Screen {
        match self.modrinth.kind() {
            Kind::ResourcePack => super::Screen::OptionsResourcePacks,
            Kind::Shader => super::Screen::OptionsVideo,
            Kind::ServerMod | Kind::ServerPlugin => self
                .world_server
                .back
                .as_ref()
                .map_or(super::Screen::CreateWorld, super::Screen::clone_screen),
        }
    }

    /// The images the Modrinth screens draw, when they changed.
    pub fn modrinth_atlas_images(&mut self) -> Option<Vec<(String, Vec<u8>, u32)>> {
        self.modrinth.take_atlas_images()
    }
}
