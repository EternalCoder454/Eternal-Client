//! Eternal: sharing a singleplayer world with friends through
//! `eternal-relay`, and joining a friend's (FRIENDS_PLAN.md phase 4).
//!
//! Hosting: the pause menu's Share to Friends asks the friends server for a
//! room (`CreateRelayRoom`); its answer carries the relay and a host ticket,
//! and [`relay_bridge::host`] carries each guest to the world's own server on
//! its loopback port. Friends see the room in our presence and join from the
//! Friends screen. Joining: Join asks for a guest ticket
//! (`RequestRelayJoin`); a loopback port here then takes the game's
//! connection like any server's, each connection with a fresh ticket.
//!
//! The state is global because the friends connection's task delivers the
//! answers and the game's loop asks after them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use eternal_friends_proto::{
    ClientMessage, InviteTarget, RoomAccess, ServerMessage, SignedTicket, hyphenate_uuid,
};
use parking_lot::Mutex;
use tokio::sync::oneshot;

use super::relay_bridge;

/// Guests a shared world takes, besides the host (the server's own
/// `max-players` is 8 too).
pub const MAX_GUESTS: u8 = 7;

/// How long the friends server may take to answer for a guest ticket.
const TICKET_WAIT: Duration = Duration::from_secs(15);

/// The world we share, as friends see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hosted {
    pub room_id: String,
    pub world_name: String,
    pub guests: u8,
    pub max_guests: u8,
}

/// An invite a friend sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub from_uuid: String,
    pub from_name: String,
    pub target: InviteTarget,
    pub expires_at: u64,
}

struct Host {
    world_name: String,
    local_port: u16,
    /// None until the friends server answers.
    room_id: Option<String>,
    guests: Arc<AtomicUsize>,
    task: Option<tokio::task::JoinHandle<()>>,
}

type Ticket = (String, SignedTicket);

struct Guest {
    room_id: String,
    /// Connections waiting for a ticket, oldest first.
    waiters: VecDeque<oneshot::Sender<Result<Ticket, String>>>,
    /// The first ticket, for the game's first connection.
    spare: Option<Ticket>,
    /// The loopback port, once the first ticket came.
    port: Option<u16>,
    task: Option<tokio::task::JoinHandle<()>>,
}

#[derive(Default)]
struct State {
    host: Option<Host>,
    guest: Option<Guest>,
    /// A join is ready: the game connects to this loopback port.
    join_port: Option<u16>,
    /// Lines for the chat (in a world) or the Friends screen.
    notices: Vec<String>,
    invites: Vec<Invite>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

fn notice(state: &mut State, line: impl Into<String>) {
    state.notices.push(line.into());
}

/// Starts sharing the world whose server listens on `local_port`.
pub fn share(world_name: String, local_port: u16) -> Result<(), String> {
    // Never held while sending: the presence path takes the connection's
    // lock first, then this one.
    {
        let mut state = STATE.lock();
        if state.host.is_some() {
            return Ok(());
        }
        state.host = Some(Host {
            world_name: world_name.clone(),
            local_port,
            room_id: None,
            guests: Arc::default(),
            task: None,
        });
    }
    let sent = super::eternal::send_command(ClientMessage::CreateRelayRoom {
        world_name,
        max_players: MAX_GUESTS,
        access: RoomAccess::FriendsOnly,
    });
    if !sent {
        STATE.lock().host = None;
        return Err("Sign in and turn on Eternal Friends to share your world".into());
    }
    Ok(())
}

/// Stops sharing: guests are dropped and friends no longer see the world.
pub fn stop_sharing() {
    let host = STATE.lock().host.take();
    if let Some(host) = host {
        if let Some(room_id) = host.room_id {
            super::eternal::send_command(ClientMessage::CloseRelayRoom { room_id });
        }
        if let Some(task) = host.task {
            task.abort();
        }
        super::eternal::push_presence();
    }
}

/// Whether sharing was asked for or runs.
pub fn is_sharing() -> bool {
    STATE.lock().host.is_some()
}

/// The world we share, once the relay took it.
pub fn hosted() -> Option<Hosted> {
    let state = STATE.lock();
    let host = state.host.as_ref()?;
    host.task.as_ref()?;
    Some(Hosted {
        room_id: host.room_id.clone()?,
        world_name: host.world_name.clone(),
        guests: host.guests.load(Ordering::Relaxed).min(255) as u8,
        max_guests: MAX_GUESTS,
    })
}

/// Invites friend `uuid` (undashed or dashed) to the world we share.
pub fn invite(uuid: &str) -> Result<(), String> {
    let Some(hosted) = hosted() else {
        return Err("Share your world first".into());
    };
    let sent = super::eternal::send_command(ClientMessage::SendInvite {
        to_uuid: hyphenate_uuid(uuid),
        target: InviteTarget::RelayRoom {
            room_id: hosted.room_id,
            world_name: hosted.world_name,
        },
    });
    if sent {
        Ok(())
    } else {
        Err("Eternal Friends isn't connected".into())
    }
}

/// Joins the world friend shares as `room_id`; [`take_join_port`] says
/// where to connect once the friends server agrees.
pub fn join(room_id: String) -> Result<(), String> {
    leave();
    let sent = super::eternal::send_command(ClientMessage::RequestRelayJoin {
        room_id: room_id.clone(),
    });
    if !sent {
        return Err("Eternal Friends isn't connected".into());
    }
    STATE.lock().guest = Some(Guest {
        room_id,
        waiters: VecDeque::new(),
        spare: None,
        port: None,
        task: None,
    });
    Ok(())
}

/// The loopback port to connect to, once a join is ready.
pub fn take_join_port() -> Option<u16> {
    STATE.lock().join_port.take()
}

/// Leaving a friend's world closes its bridge.
pub fn leave() {
    let guest = {
        let mut state = STATE.lock();
        state.join_port = None;
        state.guest.take()
    };
    if let Some(guest) = guest
        && let Some(task) = guest.task
    {
        task.abort();
    }
}

/// Back in the menus after a friend's world: its bridge closes. A join
/// still waiting for its ticket or its connection stays.
pub fn leave_finished_join() {
    let finished = {
        let state = STATE.lock();
        state.join_port.is_none() && state.guest.as_ref().is_some_and(|g| g.port.is_some())
    };
    if finished {
        leave();
    }
}

/// Lines to show: sharing started or stopped, invites, failures.
pub fn take_notices() -> Vec<String> {
    std::mem::take(&mut STATE.lock().notices)
}

/// Eternal: a notice saying something went wrong (shown red), rather
/// than news (shown green).
pub fn is_problem(line: &str) -> bool {
    line.starts_with("Couldn't") || line.starts_with("Your world is no longer shared")
}

/// Invites received and not yet expired.
pub fn invites() -> Vec<Invite> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut state = STATE.lock();
    state.invites.retain(|i| i.expires_at > now);
    state.invites.clone()
}

/// A guest ticket for one more connection to the room being joined.
fn next_ticket()
-> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Ticket, String>> + Send>> {
    Box::pin(async {
        let rx = {
            let mut state = STATE.lock();
            let Some(guest) = state.guest.as_mut() else {
                return Err("the join was cancelled".into());
            };
            if let Some(ticket) = guest.spare.take() {
                return Ok(ticket);
            }
            let (tx, rx) = oneshot::channel();
            guest.waiters.push_back(tx);
            let room_id = guest.room_id.clone();
            drop(state);
            if !super::eternal::send_command(ClientMessage::RequestRelayJoin { room_id }) {
                return Err("Eternal Friends isn't connected".into());
            }
            rx
        };
        match tokio::time::timeout(TICKET_WAIT, rx).await {
            Ok(Ok(ticket)) => ticket,
            _ => Err("the friends server didn't answer".into()),
        }
    })
}

/// Handles the friends server's answers about sharing and joining. Runs on
/// the friends connection's task, so it may spawn.
pub(crate) fn on_message(msg: &ServerMessage) {
    match msg {
        ServerMessage::RelayRoomReady {
            room_id,
            relay_addr,
            ticket,
        } => room_ready(room_id, relay_addr, ticket),
        ServerMessage::RelayJoinReady {
            room_id,
            relay_addr,
            ticket,
        } => join_ready(room_id, relay_addr, ticket),
        ServerMessage::InviteReceived {
            from_uuid,
            from_name,
            target,
            expires_at,
            ..
        } => {
            let mut state = STATE.lock();
            let line = match target {
                InviteTarget::RelayRoom { world_name, .. } => format!(
                    "{from_name} invited you to their world \"{world_name}\". \
                     Join it from the Friends screen."
                ),
                InviteTarget::Server { addr, name } => {
                    format!("{from_name} invited you to {name} ({addr}).")
                }
            };
            notice(&mut state, line);
            state.invites.retain(|i| i.from_uuid != *from_uuid);
            state.invites.push(Invite {
                from_uuid: from_uuid.clone(),
                from_name: from_name.clone(),
                target: target.clone(),
                expires_at: *expires_at,
            });
        }
        ServerMessage::Error { message, .. } => {
            let mut state = STATE.lock();
            // A refusal while sharing or joining was being set up.
            if state.host.as_ref().is_some_and(|h| h.room_id.is_none()) {
                state.host = None;
                notice(&mut state, format!("Couldn't share your world: {message}"));
            }
            if let Some(guest) = state.guest.as_mut() {
                if let Some(waiter) = guest.waiters.pop_front() {
                    let _ = waiter.send(Err(message.clone()));
                } else if guest.port.is_none() {
                    state.guest = None;
                    notice(&mut state, format!("Couldn't join: {message}"));
                }
            }
        }
        _ => {}
    }
}

fn room_ready(room_id: &str, relay_addr: &str, ticket: &SignedTicket) {
    let mut state = STATE.lock();
    let Some(host) = state.host.as_mut().filter(|h| h.room_id.is_none()) else {
        // Stopped before the answer came.
        drop(state);
        super::eternal::send_command(ClientMessage::CloseRelayRoom {
            room_id: room_id.to_owned(),
        });
        return;
    };
    host.room_id = Some(room_id.to_owned());
    let local_port = host.local_port;
    let guests = Arc::clone(&host.guests);
    let relay_addr = relay_addr.to_owned();
    let ticket = ticket.clone();
    let room = room_id.to_owned();
    host.task = Some(tokio::spawn(async move {
        let result = match relay_bridge::connect(&relay_addr, &ticket).await {
            Ok(relay) => {
                {
                    let mut state = STATE.lock();
                    notice(
                        &mut state,
                        "Your world is shared with your friends. They can join it \
                         from their Friends screen.",
                    );
                }
                super::eternal::push_presence();
                relay_bridge::host(
                    relay,
                    local_port,
                    guests,
                    Arc::new(super::eternal::push_presence),
                )
                .await
            }
            Err(e) => Err(e),
        };
        let mut state = STATE.lock();
        if state
            .host
            .as_ref()
            .is_some_and(|h| h.room_id.as_deref() == Some(room.as_str()))
        {
            state.host = None;
            let why = result.err().unwrap_or_else(|| "the relay closed it".into());
            notice(&mut state, format!("Your world is no longer shared: {why}"));
            drop(state);
            super::eternal::send_command(ClientMessage::CloseRelayRoom { room_id: room });
            super::eternal::push_presence();
        }
    }));
}

fn join_ready(room_id: &str, relay_addr: &str, ticket: &SignedTicket) {
    let mut state = STATE.lock();
    let Some(guest) = state.guest.as_mut().filter(|g| g.room_id == room_id) else {
        return;
    };
    let ticket = (relay_addr.to_owned(), ticket.clone());
    if let Some(waiter) = guest.waiters.pop_front() {
        let _ = waiter.send(Ok(ticket));
        return;
    }
    if guest.port.is_some() {
        guest.spare = Some(ticket);
        return;
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| {
        l.set_nonblocking(true)?;
        let port = l.local_addr()?.port();
        Ok((tokio::net::TcpListener::from_std(l)?, port))
    });
    match listener {
        Ok((listener, port)) => {
            guest.spare = Some(ticket);
            guest.port = Some(port);
            guest.task = Some(tokio::spawn(relay_bridge::guest(
                listener,
                Arc::new(next_ticket),
            )));
            state.join_port = Some(port);
        }
        Err(e) => {
            state.guest = None;
            notice(&mut state, format!("Couldn't join: {e}"));
        }
    }
}

#[cfg(test)]
pub(crate) fn reset_for_tests() {
    *STATE.lock() = State::default();
}

#[cfg(test)]
mod tests {
    use eternal_friends_proto::{RelayRole, RelayTicket};

    use super::*;

    fn ticket() -> SignedTicket {
        SignedTicket {
            ticket: RelayTicket {
                room_id: "r".into(),
                user_uuid: "u".into(),
                role: RelayRole::Guest,
                expires_at: 0,
            },
            signature: String::new(),
        }
    }

    #[tokio::test]
    async fn invites_become_notices_and_a_join_for_another_room_is_ignored() {
        reset_for_tests();
        on_message(&ServerMessage::InviteReceived {
            invite_id: "i".into(),
            from_uuid: "a".into(),
            from_name: "Alex".into(),
            target: InviteTarget::RelayRoom {
                room_id: "r1".into(),
                world_name: "Survival".into(),
            },
            expires_at: u64::MAX,
        });
        let notices = take_notices();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("Alex invited you to their world \"Survival\""));
        assert_eq!(invites().len(), 1);
        // Not joining anything: a stray answer opens no port.
        on_message(&ServerMessage::RelayJoinReady {
            room_id: "r1".into(),
            relay_addr: "127.0.0.1:1".into(),
            ticket: ticket(),
        });
        assert_eq!(take_join_port(), None);
        reset_for_tests();
    }
}
