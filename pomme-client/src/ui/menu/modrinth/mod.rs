// Eternal: the Modrinth browser's screens. `state.rs` holds what's fetched and
// what runs on worker threads, `browse.rs` and `project.rs` draw the two
// screens. Every request and every disk read runs through `BgLoad`; a frame
// only polls. GPL-3.0-or-later.

mod browse;
mod project;
mod state;
mod widgets;

pub(super) use state::ModrinthUi;

use crate::app::core::AppCore;
use crate::modrinth::api::Kind;

/// Run once a frame beside the resource pack screen's own work: keeps the
/// set of enabled pack files current for updates, and turns a pack back on
/// once its replacement has been scanned in.
pub(crate) fn pump(core: &mut AppCore) {
    if !core.menu.modrinth.needs_pack_state() {
        return;
    }
    let packs = core.completed_resource_packs();
    let enabled: std::collections::HashSet<String> = core
        .completed_resource_ids()
        .iter()
        .filter_map(|id| packs.iter().find(|p| p.id() == id))
        .filter_map(|p| p.location().id.strip_prefix("file/").map(str::to_owned))
        .collect();
    core.menu.modrinth.set_enabled_files(enabled);

    let scanning = core.menu.rescan_packs || core.menu.pack_scan.is_some();
    if let Some(name) = core.menu.modrinth.reenable_target(scanning) {
        let location = format!("file/{name}");
        let id = core
            .resource_catalog()
            .available_packs()
            .find(|p| p.location().id == location)
            .map(|p| p.id().clone());
        if let Some(id) = id {
            core.menu.modrinth.reenable_done();
            core.menu.toggle_resource_pack(id, true);
        }
    }
}

impl super::MainMenu {
    /// A button's entry into the browser for `kind`.
    pub(super) fn open_modrinth(
        &mut self,
        kind: Kind,
        key_bindings: &crate::app::input::key_bindings::KeyBindings,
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
        }
    }

    /// The images the Modrinth screens draw, when they changed.
    pub(super) fn modrinth_atlas_images(&mut self) -> Option<Vec<(String, Vec<u8>, u32)>> {
        self.modrinth.take_atlas_images()
    }
}
