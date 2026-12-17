//! Eternal: opens the integrated server to other players, as vanilla's
//! "Open to LAN" does.
//!
//! Guests connect over TCP to the port and are served by the same server as
//! the local player (whose own connection stays the in-memory pipe). While
//! open, a beacon in vanilla's `LanServerPinger` format goes to
//! 224.0.2.60:4445 every 1.5 s, so the Multiplayer screen of anyone on the
//! network lists the world. The server config is offline (the host's own
//! connection is an in-process pipe), so each guest connection carries its own
//! login policy: with a signed-in host guests are encrypted and verified with
//! the session server as in vanilla's LAN; with an offline host they are not
//! verified. Guests cannot take the name or UUID of a connected player.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use socket2::{Domain, Protocol, Socket, Type};
use steel_core::config::CompressionInfo;
use steel_core::server::Server;
use steel_login::{GuestLogin, JavaTcpClient, ServerConnectionSession};
use tokio::net::{TcpListener, UdpSocket};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

/// Vanilla's LAN multicast group and port.
pub const MULTICAST: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 2, 60), 4445);

/// How many players the server admits once it is open (vanilla's LAN cap is
/// the player list's, 8 here as for a small party).
pub const MAX_GUESTS: u32 = 8;

enum Request {
    Open(std::net::TcpListener, String, GuestLogin),
    Close,
}

/// What the client asked for, picked up by the server's housekeeping loop.
#[derive(Default)]
pub(crate) struct LanControl {
    requests: Mutex<Vec<Request>>,
    port: AtomicU16,
}

impl LanControl {
    pub(crate) fn open(
        &self,
        requested: u16,
        motd: &str,
        guests: GuestLogin,
    ) -> Result<u16, String> {
        if self.port() != 0 {
            return Err("already open".to_owned());
        }
        let listener = bind_dual_stack(requested)
            .map_err(|error| format!("could not listen on port {requested}: {error}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        self.port.store(port, Ordering::Relaxed);
        self.requests
            .lock()
            .expect("lan requests")
            .push(Request::Open(listener, beacon_text(motd), guests));
        Ok(port)
    }

    pub(crate) fn close(&self) {
        self.port.store(0, Ordering::Relaxed);
        self.requests
            .lock()
            .expect("lan requests")
            .push(Request::Close);
    }

    pub(crate) fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed)
    }

    /// Applies what was asked since the last call. `open` is the running
    /// listener, if any.
    pub(crate) fn apply(
        &self,
        open: &mut Option<CancellationToken>,
        server: &Arc<Server>,
        cancel: &CancellationToken,
        tasks: &TaskTracker,
    ) {
        let requests: Vec<_> = std::mem::take(&mut *self.requests.lock().expect("lan requests"));
        for request in requests {
            match request {
                Request::Close => {
                    if let Some(token) = open.take() {
                        token.cancel();
                    }
                }
                Request::Open(listener, text, guests) => {
                    if let Some(token) = open.take() {
                        token.cancel();
                    }
                    let token = cancel.child_token();
                    let port = listener.local_addr().map_or(0, |a| a.port());
                    let Ok(listener) = TcpListener::from_std(listener) else {
                        continue;
                    };
                    tasks.spawn(accept_loop(
                        listener,
                        Arc::clone(server),
                        token.clone(),
                        tasks.clone(),
                        guests,
                    ));
                    tokio::spawn(announce(text, port, token.clone()));
                    *open = Some(token);
                }
            }
        }
    }
}

async fn accept_loop(
    listener: TcpListener,
    server: Arc<Server>,
    cancel: CancellationToken,
    tasks: TaskTracker,
    guests: GuestLogin,
) {
    // The local player is id 0.
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let session = Arc::new(ServerConnectionSession::default());
    loop {
        let accepted = tokio::select! {
            () = cancel.cancelled() => break,
            accepted = listener.accept() => accepted,
        };
        let Ok((stream, address)) = accepted else {
            continue;
        };
        let _ = stream.set_nodelay(true);
        let (client, outgoing, incoming) = JavaTcpClient::new(
            stream,
            address,
            NEXT_ID.fetch_add(1, Ordering::Relaxed),
            cancel.child_token(),
            Arc::clone(&server),
            Arc::clone(&session),
            tasks.clone(),
        );
        client.set_guest_login(guests.clone());
        let client = Arc::new(client);
        client.start_outgoing_packet_task(outgoing);
        client.start_incoming_packet_task(incoming);
    }
}

/// Environment variable naming a session server's `hasJoined` URL, for tests
/// against a mock. Unset is Mojang's.
pub const SESSION_SERVER_ENV: &str = "ETERNAL_SESSION_SERVER";

/// Binds a dual-stack IPv6+IPv4 listener (`[::]:port`, `IPV6_V6ONLY = false`)
/// so both LAN IPv4 and direct IPv6 peers can connect; falls back to IPv4-only
/// on hosts without IPv6.
fn bind_dual_stack(port: u16) -> std::io::Result<std::net::TcpListener> {
    if let Ok(sock) = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP)) {
        let _ = sock.set_reuse_address(true);
        let _ = sock.set_only_v6(false);
        let addr = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, port, 0, 0));
        if sock.bind(&addr.into()).is_ok() && sock.listen(128).is_ok() {
            return Ok(sock.into());
        }
    }
    std::net::TcpListener::bind(SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::UNSPECIFIED,
        port,
    )))
}

/// The login policy for guests: verified when the host is signed in, and
/// vanilla zlib-compressed (`threshold = 256, level = 4`) so shared worlds over
/// LAN or `eternal-relay` cut chunk & entity bandwidth by ~70-85% while keeping
/// the host's in-process connection zero-overhead.
#[must_use]
pub fn guest_login(host_signed_in: bool) -> GuestLogin {
    GuestLogin {
        online: host_signed_in,
        auth_server: std::env::var(SESSION_SERVER_ENV)
            .ok()
            .filter(|url| !url.is_empty()),
        compression: Some(CompressionInfo::default()),
    }
}

/// Vanilla's `LanServerPinger.createPingString`.
#[must_use]
pub fn beacon_text(motd: &str) -> String {
    // The text is delimited by tags, so none may appear inside it.
    ["[MOTD]", "[/MOTD]", "[AD]", "[/AD]"]
        .iter()
        .fold(motd.to_owned(), |text, tag| text.replace(tag, ""))
}

#[must_use]
pub fn beacon_packet(motd: &str, port: u16) -> String {
    format!("[MOTD]{motd}[/MOTD][AD]{port}[/AD]")
}

async fn announce(motd: String, port: u16, cancel: CancellationToken) {
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await else {
        return;
    };
    let _ = socket.set_multicast_ttl_v4(4);
    let mut interval = tokio::time::interval(Duration::from_millis(1500));
    loop {
        tokio::select! {
            () = cancel.cancelled() => break,
            _ = interval.tick() => {}
        }
        let _ = socket
            .send_to(beacon_packet(&motd, port).as_bytes(), MULTICAST)
            .await;
    }
}

/// Reads a beacon: the MOTD and the port, or `None` if it is not one.
#[must_use]
pub fn parse_beacon(text: &str) -> Option<(String, u16)> {
    let motd = between(text, "[MOTD]", "[/MOTD]").unwrap_or("missing no");
    let port = between(text, "[AD]", "[/AD]")?.trim().parse::<u16>().ok()?;
    (port >= 1).then(|| (motd.to_owned(), port))
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beacon_round_trips() {
        let packet = beacon_packet("Zac's world", 25565);
        assert_eq!(packet, "[MOTD]Zac's world[/MOTD][AD]25565[/AD]");
        assert_eq!(
            parse_beacon(&packet),
            Some(("Zac's world".to_owned(), 25565))
        );
    }

    #[test]
    fn beacon_rejects_junk() {
        assert_eq!(parse_beacon("hello"), None);
        assert_eq!(parse_beacon("[MOTD]a[/MOTD][AD]notaport[/AD]"), None);
        assert_eq!(parse_beacon("[MOTD]a[/MOTD][AD]0[/AD]"), None);
    }

    #[test]
    fn motd_cannot_break_the_framing() {
        let text = beacon_text("a[/MOTD][AD]1[/AD]");
        assert_eq!(
            parse_beacon(&beacon_packet(&text, 5000)).map(|b| b.1),
            Some(5000)
        );
    }
}
