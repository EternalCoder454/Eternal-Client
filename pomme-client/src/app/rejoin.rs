//! Eternal: the rejoin `net::protocol_hint` asks for when a server says
//! "Incompatible client! Please use 26.4". Like a transfer, it drops the
//! connection and joins again under the connecting screen; the join takes the
//! preference the hint just stored.

use super::*;

/// Leaves the server and joins it again; `None` when no rejoin is waiting.
pub(super) fn rejoin(
    core: &mut AppCore,
    gfx: Gfx,
    panorama: Panorama,
    connection: ConnectionHandle,
) -> AppPhase {
    let Some(request) = eternal_net_client::net::protocol_hint::take_rejoin() else {
        return leave_world(core, gfx, panorama, connection, None, AfterSaving::Menu);
    };
    tracing::info!(
        "Rejoining {} as protocol {}",
        request.address,
        request.protocol
    );
    match leave_world(core, gfx, panorama, connection, None, AfterSaving::Menu) {
        AppPhase::InMenu { gfx, panorama } => {
            let joined = core.menu.saved_server(&request.address);
            core.begin_server_packs(Some(joined.clone()));
            let username = core.user.username.clone();
            core.menu.remember_join(&joined, &username, None);
            let args = in_menu::connect_args(
                core,
                Transport::Remote {
                    server: request.address,
                    protocol: None,
                },
                username,
            );
            start_connecting(core, gfx, panorama, args, None)
        }
        other => other,
    }
}
