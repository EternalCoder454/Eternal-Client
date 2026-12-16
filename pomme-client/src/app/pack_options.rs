//! Applying the resource pack screen's choices to the whole app (Eternal:
//! from `ui/menu/options.rs` and the Modrinth browser, 2026-12-15 crate
//! split: these need the app core, which the UI crate can't see).

use eternal_client_core::ui::menu::options::{available_resource_packs, selected_resource_packs};
use eternal_render::renderer::Renderer;

use crate::app::core::AppCore;
use crate::app::phases::in_game::GameState;

pub fn sync_resource_packs(core: &mut AppCore) {
    let revision = core.resource_completion_revision();
    if core.menu.resource_completion_revision != revision {
        let packs = core.completed_resource_packs();
        let selected_ids = core.completed_resource_ids();
        let active = selected_resource_packs(
            selected_ids,
            |id| packs.iter().find(|pack| pack.id() == id),
            |id| core.is_completed_server_resource_pack(id),
        );
        let available = available_resource_packs(packs.iter(), selected_ids, |id| {
            core.is_completed_server_resource_pack(id)
        });
        core.menu.active_packs = active;
        core.menu.available_packs = available;
        core.menu.resource_completion_revision = revision;
    }
    let revision = core.asset_reload_revision();
    if core.menu.asset_reload_revision != revision {
        core.menu.reload_assets = false;
        core.menu.reload_fonts = false;
        core.menu.asset_reload_revision = revision;
    }
}

pub fn apply_resource_pack_options(
    core: &mut AppCore,
    renderer: &mut Renderer,
    game: Option<&mut GameState>,
) {
    // Eternal: the folder is walked and every `pack.mcmeta` read on a worker;
    // the main thread only builds the catalog from that, with no disk access.
    // The screen shows the current list until the scan lands.
    if std::mem::take(&mut core.menu.rescan_packs) {
        let scan = core.folder_scan_params();
        core.menu.pack_scan = Some(eternal_client_core::ui::menu::bg_load::BgLoad::spawn(
            move || scan.run(),
        ));
    }
    if let Some(scanned) = core.menu.pack_scan.as_ref().and_then(|load| load.poll()) {
        core.menu.pack_scan = None;
        core.rescan_resource_packs_with(scanned);
        core.menu.available_packs = available_resource_packs(
            core.resource_catalog().available_packs(),
            core.completed_resource_ids(),
            |id| core.is_server_resource_pack(id),
        );
    }
    // Eternal (as the RRLS mod does): a reload never stops the game. Toggles
    // made while one builds queue up and go in together when it lands, so
    // clicking through packs never waits on a frame.
    if let Some(toggle) = core.menu.pack_toggle.take() {
        core.queued_pack_toggles.push(toggle);
        core.reload_queued = true;
    }
    if std::mem::take(&mut core.menu.reload_assets) {
        core.reload_queued = true;
    }
    if core.reload_queued && !core.reload_in_flight() {
        core.reload_queued = false;
        let toggles = std::mem::take(&mut core.queued_pack_toggles);
        let started = std::time::Instant::now();
        if let Err(error) = core.reload_resource_selection(&toggles, renderer, game) {
            tracing::warn!(%error, "Resource pack activation or asset refresh failed");
        }
        tracing::info!(
            "Resource reload started in {:.1} ms on the main thread",
            started.elapsed().as_secs_f32() * 1000.0
        );
        sync_resource_packs(core);
    }
    // Eternal: Modrinth updates keep an enabled pack enabled.
    modrinth_pump(core);
}

/// Run once a frame beside the resource pack screen's own work: keeps the
/// set of enabled pack files current for updates, and turns a pack back on
/// once its replacement has been scanned in.
fn modrinth_pump(core: &mut AppCore) {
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
