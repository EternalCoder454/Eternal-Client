//! Eternal: a singleplayer world's `icon.png`, the picture its row shows
//! in the world list. Vanilla `GameRenderer.tryTakeScreenshotIfNeeded`
//! takes it once, shortly after the first join of a world without one,
//! with the HUD left out. The moment the player is first in the world also
//! runs what a local server held back for it (the bonus chest).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eternal_client_core::singleplayer::World;

use super::phases::Gfx;
use super::phases::in_game::GameState;

/// Long enough after joining for the terrain around the player to be in.
const SETTLE: Duration = Duration::from_secs(4);

#[derive(Default)]
pub enum IconState {
    /// Not looked at yet.
    #[default]
    Unknown,
    /// No icon yet: taken once the world has been showing for [`SETTLE`].
    Waiting {
        since: Instant,
        path: PathBuf,
    },
    /// This frame draws without the HUD for the icon; F1's own state comes
    /// back next frame.
    Capturing {
        hide_gui: bool,
    },
    Done,
}

pub fn tick(gfx: &mut Gfx, game: &mut GameState, world: Option<&World>) {
    match &game.world_icon {
        IconState::Unknown => {
            let Some(world) = world else {
                game.world_icon = IconState::Done;
                return;
            };
            if !game.client_loaded {
                return;
            }
            // Eternal: what waited for the player (the bonus chest).
            world.on_joined();
            let path = world.dir().join("icon.png");
            game.world_icon = if path.exists() {
                IconState::Done
            } else {
                IconState::Waiting {
                    since: Instant::now(),
                    path,
                }
            };
        }
        IconState::Waiting { since, path } => {
            // Only the world itself: no screen, chat or pause menu over it.
            if !game.client_loaded || !game.input_live() {
                return;
            }
            if since.elapsed() < SETTLE {
                return;
            }
            let path = path.clone();
            game.world_icon = IconState::Capturing {
                hide_gui: game.hide_gui,
            };
            game.hide_gui = true;
            gfx.renderer.request_world_icon(path);
        }
        IconState::Capturing { hide_gui } => {
            game.hide_gui = *hide_gui;
            game.world_icon = IconState::Done;
        }
        IconState::Done => {}
    }
}
