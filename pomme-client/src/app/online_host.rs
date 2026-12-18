//! Eternal: Open to LAN, driven from the pause menu's button, and the
//! presence friends see while it runs. Vanilla's
//! `IntegratedServer.publishServer` and `PresenceHandler`; the transport is in
//! `pomme_singleplayer::lan`.

use eternal_client_core::friends::sharing;
use eternal_client_core::online::{self, Activity};
use eternal_client_core::singleplayer::World;
use eternal_text::text_span::TextSpan;

use crate::app::core::AppCore;
use crate::app::phases::in_game::GameState;

const GREEN: [f32; 4] = eternal_text::text::rgb(0x55FF55);
const LIGHT_PURPLE: [f32; 4] = eternal_text::text::rgb(0xFF55FF);
const RED: [f32; 4] = eternal_text::text::rgb(0xFF5555);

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
            game.chat.push_message(invite_spans(online::lan_port()));
        }
    }
    // Eternal: Share to Friends, for a world on its own server
    // (`friends::sharing`).
    online::set_in_world(true);
    let local_port = world.and_then(World::local_port).unwrap_or(0);
    online::set_local_world_port(local_port);
    if online::take_share_toggle() && local_port != 0 {
        if sharing::is_sharing() {
            sharing::stop_sharing();
            game.chat.push_message(vec![TextSpan::new(
                "Your world is no longer shared".to_owned(),
                RED,
            )]);
        } else {
            let name = if core.presence_world.is_empty() {
                "World".to_owned()
            } else {
                core.presence_world.clone()
            };
            match sharing::share(name, local_port) {
                Ok(()) => game.chat.push_message(vec![TextSpan::new(
                    "Sharing your world with your friends...".to_owned(),
                    GREEN,
                )]),
                Err(e) => game.chat.push_message(vec![TextSpan::new(e, RED)]),
            }
        }
    }
    // Eternal Friends chat: new direct and group messages (`friends::chat`).
    for line in eternal_client_core::friends::chat::take_notices() {
        game.chat
            .push_message(vec![TextSpan::new(line, LIGHT_PURPLE)]);
    }
    // Eternal: problems in red, news in green.
    for line in sharing::take_notices() {
        let color = if sharing::is_problem(&line) {
            RED
        } else {
            GREEN
        };
        game.chat.push_message(vec![TextSpan::new(line, color)]);
    }
    // The Friends key: pause, then the screen over it.
    if online::take_friends_request() && !game.options_from_game && !game.paused {
        game.paused = true;
        core.menu.open_friends_in_game(&core.input.key_bindings);
        game.options_from_game = true;
    }
    // Eternal: the Social Interactions key, the same way.
    if eternal_client_core::ui::social::take_open_request()
        && !game.options_from_game
        && !game.paused
    {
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

/// The invite line for the port, with this machine's network address: the
/// code copies when clicked, and the line says where friends paste it.
#[must_use]
pub fn invite_spans(port: u16) -> Vec<TextSpan> {
    use eternal_input::chat_component::{ClickEvent, Component, HoverEvent, ResolvedStyle};
    let Some(ip) = online::local_ipv4() else {
        return vec![TextSpan::new(format!("Open on port {port}"), GREEN)];
    };
    let code = online::encode_invite(std::net::SocketAddrV4::new(ip, port));
    let mut code_span = TextSpan::new(code.clone(), eternal_text::text::rgb(0xFFFF55));
    code_span.underline = true;
    code_span.component_style = Some(std::sync::Arc::new(ResolvedStyle {
        underlined: true,
        click_event: Some(ClickEvent::CopyToClipboard(code)),
        hover_event: Some(HoverEvent::Text(Box::new(Component::text("Click to copy")))),
        ..Default::default()
    }));
    vec![
        TextSpan::new("Invite code: ".into(), GREEN),
        code_span,
        TextSpan::new(
            " (click to copy). Friends paste it in Multiplayer > Direct Connection; \
             on your network they also see the world in the server list."
                .into(),
            GREEN,
        ),
    ]
}

/// Closing the world ends the LAN state, sharing, and a friend's world's
/// relay bridge.
pub fn reset() {
    online::set_lan_port(0);
    online::set_local_world_port(0);
    online::set_in_world(false);
    sharing::stop_sharing();
    sharing::leave_finished_join();
    // In menus the Chats tab's counts say what came; no chat lines pile up.
    drop(eternal_client_core::friends::chat::take_notices());
}
