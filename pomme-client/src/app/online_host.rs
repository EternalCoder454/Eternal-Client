//! Eternal: Open to LAN, driven from the pause menu's button, and the
//! presence friends see while it runs. Vanilla's
//! `IntegratedServer.publishServer` and `PresenceHandler`; the transport is in
//! `pomme_singleplayer::lan`.

use crate::app::core::AppCore;
use crate::app::phases::in_game::GameState;
use crate::online::{self, Activity};
use crate::singleplayer::World;
use crate::ui::text::TextSpan;

const GREEN: [f32; 4] = crate::ui::common::rgb(0x55FF55);
const RED: [f32; 4] = crate::ui::common::rgb(0xFF5555);

/// Each frame in a world: applies a pending Open to LAN toggle and updates
/// our presence.
pub fn tick(core: &mut AppCore, game: &mut GameState, world: Option<&World>) {
    let mut toggled = None;
    if online::take_lan_toggle()
        && let Some(world) = world
    {
        if online::lan_port() != 0 {
            world.close_lan();
            online::set_lan_port(0);
            toggled = Some((
                "This world is no longer open to multiplayer".to_owned(),
                RED,
            ));
        } else {
            let motd = world.dir().file_name().map_or_else(
                || "Eternal world".to_owned(),
                |n| n.to_string_lossy().into_owned(),
            );
            let signed_in = core.user.access_token.is_some();
            toggled = Some(match world.open_lan(0, &motd, signed_in) {
                Ok(port) => {
                    online::set_lan_port(port);
                    let note = if signed_in {
                        ""
                    } else {
                        ". You are not signed in, so guests are not verified"
                    };
                    (format!("Local game hosted on port {port}{note}"), GREEN)
                }
                Err(error) => (format!("Unable to host local game: {error}"), RED),
            });
        }
    }
    if let Some((text, color)) = toggled {
        game.chat.push_message(vec![TextSpan::new(text, color)]);
        if online::lan_port() != 0 {
            let line = invite_line(online::lan_port());
            game.chat.push_message(vec![TextSpan::new(line, GREEN)]);
        }
    }
    // The Friends key: pause, then the screen over it.
    if online::take_friends_request() && !game.options_from_game && !game.paused {
        game.paused = true;
        core.menu.open_friends_in_game(&core.input.key_bindings);
        game.options_from_game = true;
    }
    // Eternal: the Social Interactions key, the same way.
    if crate::ui::social::take_open_request() && !game.options_from_game && !game.paused {
        game.paused = true;
        core.menu.open_social_in_game(&core.input.key_bindings);
        game.options_from_game = true;
    }
    core.menu.tick_presence(Activity {
        singleplayer: world.is_some(),
        lan_open: online::lan_port() != 0,
        on_server: world.is_none(),
    });
}

/// The invite code for the port, with this machine's network address.
#[must_use]
pub fn invite_line(port: u16) -> String {
    match online::local_ipv4() {
        Some(ip) => format!(
            "Invite code: {} (friends on your network can also find it in Multiplayer)",
            online::encode_invite(std::net::SocketAddrV4::new(ip, port))
        ),
        None => format!("Open on port {port}"),
    }
}

/// Closing the world ends the LAN state.
pub fn reset() {
    online::set_lan_port(0);
}
