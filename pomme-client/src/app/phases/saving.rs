use eternal_client_core::singleplayer::World;
use eternal_client_core::ui::hud::saving_level_text;

use crate::app::core::AppCore;
use crate::app::phases::{Gfx, Panorama, draw_status};

/// Vanilla's `disconnect` holds this screen until the server reports itself
/// shut down. Returns whether it has. A server that never does keeps the
/// screen up, as vanilla's `waitForServer` loop would; closing the window
/// then waits too.
pub fn update_saving(
    core: &mut AppCore,
    dt: f32,
    gfx: &mut Gfx,
    panorama: &mut Panorama,
    world: &World,
) -> bool {
    draw_status(core, dt, gfx, panorama, saving_level_text(), None, None);
    world.is_closed()
}
