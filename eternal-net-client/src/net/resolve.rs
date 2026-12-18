//! Resolve a server address to connectable socket addresses, IPv4 first.
//!
//! The "first" resolved IP can be an unreachable IPv6 on a dual-stack host,
//! such as a NAT64-synthesized AAAA whose gateway doesn't route while the
//! plain IPv4 is fine. We gather every address we can, prefer IPv4, and let
//! the caller try them in order so a dead IPv6 doesn't blackhole the
//! connection.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::LazyLock;
use std::time::Duration;

use hickory_resolver::config::{GOOGLE, ResolverConfig};
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::proto::rr::{Name, RData};
use hickory_resolver::{Resolver, TokioResolver};
use pomme_protocol::status::{self, ClientIntent, Intention, ServerStatus, StatusPacket};
use thiserror::Error;
use tokio::net::TcpStream;

use super::address::{DEFAULT_PORT, ServerAddr};
use super::conn::Conn;

/// Why an address didn't resolve.
#[derive(Debug, Error)]
#[error("{0}")]
pub struct ResolveError(String);

impl ResolveError {
    fn new(why: impl ToString) -> Self {
        Self(why.to_string())
    }
}

static RESOLVER: LazyLock<TokioResolver> = LazyLock::new(|| {
    Resolver::builder_tokio()
        .unwrap_or_else(|_| {
            tracing::warn!("System DNS resolver unavailable; falling back to Google DNS.");
            Resolver::builder_with_config(
                ResolverConfig::udp_and_tcp(&GOOGLE),
                TokioRuntimeProvider::new(),
            )
        })
        .build()
        .expect("DNS resolver")
});

/// Vanilla `ServerNameResolver.resolveAddress`: `server`'s address, or its SRV
/// redirect's when it has one.
async fn resolve_address(server: &ServerAddr) -> Result<SocketAddr, ResolveError> {
    // Eternal: the host's own address is looked up alongside the SRV record
    // rather than after it, so a server without one (most) costs one DNS
    // round trip, not two.
    let (redirect, direct) = tokio::join!(srv_redirect(server), lookup_ip(server));
    let key = (server.host.to_ascii_lowercase(), server.port);
    {
        let mut names = SRV_NAMES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &redirect {
            Some(r) => names.insert(key, r.clone()),
            None => names.remove(&key),
        };
    }
    match redirect {
        Some(redirect) => lookup_ip(&redirect).await,
        None => direct,
    }
}

/// Eternal: each typed address's SRV target, for the handshake.
static SRV_NAMES: LazyLock<std::sync::Mutex<std::collections::HashMap<(String, u16), ServerAddr>>> =
    LazyLock::new(Default::default);

/// Eternal: a `transfer`'s properties, for the next login to its address.
static TRANSFER_PROPERTIES: std::sync::Mutex<Option<((String, u16), Vec<(String, String)>)>> =
    std::sync::Mutex::new(None);

/// Keeps a transfer's 26.4 properties for the handshake that follows it.
pub fn set_transfer_properties(host: &str, port: u16, properties: Vec<(String, String)>) {
    *TRANSFER_PROPERTIES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some(((host.to_ascii_lowercase(), port), properties));
}

/// The protocol whose handshake carries properties in its host (26.4).
const PROPERTIES_SINCE: i32 = 778;

/// Vanilla 26.4 `ServerConnectionDetails.remoteConnection` and
/// `hostForIntentPacket`: the host and port the handshake names. After an
/// SRV redirect that's the target, with the typed address as `_o`; a
/// transfer's properties ride along, as `host?key=value&...` with each part
/// form-URL-encoded (`QueryProperties.asString`). Before 26.4 the bare
/// (redirected) host.
fn intent_host(server: &ServerAddr, intent: ClientIntent) -> (String, u16) {
    let named = handshake_name(server);
    let protocol = match intent {
        ClientIntent::Status => status_protocol(),
        ClientIntent::Login | ClientIntent::Transfer => eternal_core::version::session_protocol(),
    };
    if protocol < PROPERTIES_SINCE {
        return (named.host, named.port);
    }
    let mut properties = Vec::new();
    if intent != ClientIntent::Status {
        let mut held = TRANSFER_PROPERTIES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if held
            .as_ref()
            .is_some_and(|(at, _)| *at == (server.host.to_ascii_lowercase(), server.port))
        {
            properties = held.take().map(|(_, p)| p).unwrap_or_default();
        }
    }
    let same = named == *server;
    let has_origin = properties.iter().any(|(k, _)| k == "_o");
    if !(same && !has_origin) {
        properties.retain(|(k, _)| k != "_o");
        if !same {
            properties.push(("_o".to_owned(), format!("{}:{}", server.host, server.port)));
        }
    }
    let host = if same {
        server.host.clone()
    } else {
        named.host
    };
    (with_properties(host, &properties), named.port)
}

/// `host?k=v&k2` with Java `URLEncoder` escaping; an empty value is the
/// key alone.
fn with_properties(host: String, properties: &[(String, String)]) -> String {
    if properties.is_empty() {
        return host;
    }
    let mut out = host;
    out.push('?');
    for (i, (key, value)) in properties.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        form_encode(&mut out, key);
        if !value.is_empty() {
            out.push('=');
            form_encode(&mut out, value);
        }
    }
    out
}

/// Java `URLEncoder.encode(s, UTF_8)`: letters, digits and `.-*_` as they
/// are, space as `+`, every other byte `%XX`.
fn form_encode(out: &mut String, s: &str) {
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
}

/// Vanilla `ConnectScreen` and `ServerStatusPinger`: the handshake names
/// the address after SRV resolution (`ResolvedServerAddress.getHostName`),
/// not the one typed. Proxies and shared hosts route on that name.
fn handshake_name(server: &ServerAddr) -> ServerAddr {
    SRV_NAMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&(server.host.to_ascii_lowercase(), server.port))
        .cloned()
        .unwrap_or_else(|| server.clone())
}

/// `server`'s first A/AAAA record, or the IP it already is.
async fn lookup_ip(server: &ServerAddr) -> Result<SocketAddr, ResolveError> {
    if let Ok(ip) = server.host.parse() {
        return Ok(SocketAddr::new(ip, server.port));
    }
    // As ASCII: read as UTF-8, a name with an underscore in it (an SRV
    // target can have one) is refused.
    let name = Name::from_ascii(&server.host).map_err(ResolveError::new)?;
    let lookup = RESOLVER.lookup_ip(name).await.map_err(ResolveError::new)?;
    let ip = lookup
        .iter()
        .next()
        .ok_or_else(|| ResolveError::new("No A/AAAA record found"))?;
    Ok(SocketAddr::new(ip, server.port))
}

/// Eternal: how long a resolution is reused. The server list pings every
/// server as it opens, so a join from it needs no DNS at all.
const RESOLVED_TTL: Duration = Duration::from_secs(60);

type ResolvedCache = std::sync::Mutex<
    std::collections::HashMap<(String, u16), (std::time::Instant, Vec<SocketAddr>)>,
>;

static RESOLVED: LazyLock<ResolvedCache> = LazyLock::new(Default::default);

/// Vanilla `ServerRedirectHandler`: the target of `_minecraft._tcp.<host>`'s
/// first SRV record, asked for only on the default port.
async fn srv_redirect(server: &ServerAddr) -> Option<ServerAddr> {
    if server.port != DEFAULT_PORT {
        return None;
    }
    let lookup = RESOLVER
        .srv_lookup(format!("_minecraft._tcp.{}", server.host))
        .await
        .ok()?;
    let RData::SRV(srv) = &lookup.answers().first()?.data else {
        return None;
    };
    Some(ServerAddr {
        host: srv.target.to_ascii(),
        port: srv.port,
    })
}

/// Socket addresses to try in order: IPv4 first, the SRV-correct ones ahead
/// of the system-resolver fallbacks.
pub async fn resolve_candidates(server: &ServerAddr) -> Result<Vec<SocketAddr>, ResolveError> {
    let key = (server.host.to_ascii_lowercase(), server.port);
    if let Some((at, candidates)) = RESOLVED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
        && at.elapsed() < RESOLVED_TTL
    {
        return Ok(candidates.clone());
    }
    let candidates = resolve_uncached(server).await?;
    RESOLVED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(key, (std::time::Instant::now(), candidates.clone()));
    Ok(candidates)
}

/// Forgets `server`'s resolution, so a failed connect looks it up afresh.
fn forget_resolved(server: &ServerAddr) {
    RESOLVED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&(server.host.to_ascii_lowercase(), server.port));
}

async fn resolve_uncached(server: &ServerAddr) -> Result<Vec<SocketAddr>, ResolveError> {
    let mut candidates: Vec<SocketAddr> = Vec::new();

    // An IP literal needs no DNS; an SRV lookup for one stalls badly on
    // resolvers that drop the query.
    if let Ok(ip) = server.host.parse::<IpAddr>() {
        push_with_nat64(&mut candidates, SocketAddr::new(ip, server.port));
        return Ok(candidates);
    }

    // Bound both lookups so a stalled resolver can't hold the connection
    // hostage. The system resolver runs concurrently as a fallback; it also
    // covers `localhost`, which hickory can end up sending to DNS on Windows.
    // Eternal: once the primary answers, the fallback gets only a short
    // grace instead of up to its full 5 s; it's rarely needed then.
    let fallback = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((server.host.as_str(), server.port)),
    );
    tokio::pin!(fallback);
    let primary = tokio::time::timeout(Duration::from_secs(2), resolve_address(server));
    let (primary, extra) = tokio::select! {
        primary = primary => {
            let primary =
                primary.unwrap_or_else(|_| Err(ResolveError::new("resolution timed out")));
            let grace = if primary.is_ok() {
                Duration::from_millis(30)
            } else {
                Duration::from_secs(5)
            };
            let extra = tokio::time::timeout(grace, &mut fallback).await.ok();
            (primary, extra.and_then(Result::ok))
        }
        extra = &mut fallback => {
            let primary = tokio::time::timeout(Duration::from_secs(2), resolve_address(server))
                .await
                .unwrap_or_else(|_| Err(ResolveError::new("resolution timed out")));
            (primary, extra.ok())
        }
    };
    let extra: Vec<SocketAddr> = extra
        .and_then(Result::ok)
        .map(Iterator::collect)
        .unwrap_or_default();

    match primary {
        Ok(addr) => push_with_nat64(&mut candidates, addr),
        Err(e) if extra.is_empty() => return Err(e),
        Err(e) => tracing::warn!(
            "Resolving {} failed ({e}); using system resolver",
            server.host
        ),
    }
    candidates.extend(extra);

    // Dedup while preserving SRV priority, then interleave IPv4 and IPv6
    // (IPv4 first for NAT64 safety, then alternating families per RFC 8305 so a
    // dead IPv4 pool doesn't delay trying reachable IPv6).
    let mut seen = HashSet::new();
    candidates.retain(|a| seen.insert(*a));
    Ok(interleave_families(candidates))
}

fn interleave_families(candidates: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let (v4, v6): (Vec<_>, Vec<_>) = candidates.into_iter().partition(SocketAddr::is_ipv4);
    let mut out = Vec::with_capacity(v4.len() + v6.len());
    let mut i4 = v4.into_iter();
    let mut i6 = v6.into_iter();
    loop {
        match (i4.next(), i6.next()) {
            (Some(a), Some(b)) => {
                out.push(a);
                out.push(b);
            }
            (Some(a), None) => {
                out.push(a);
                out.extend(i4);
                break;
            }
            (None, Some(b)) => {
                out.push(b);
                out.extend(i6);
                break;
            }
            (None, None) => break,
        }
    }
    out
}

/// Push `addr`, preceded by its embedded IPv4 if it's a NAT64-mapped IPv6
/// (well-known 64:ff9b::/96 prefix): that IPv4 is reachable even when the
/// NAT64 gateway isn't. Keeps the original (possibly SRV-resolved) port.
fn push_with_nat64(candidates: &mut Vec<SocketAddr>, addr: SocketAddr) {
    if let IpAddr::V6(v6) = addr.ip()
        && let Some(v4) = nat64_embedded_ipv4(v6)
    {
        candidates.push(SocketAddr::new(IpAddr::V4(v4), addr.port()));
    }
    candidates.push(addr);
}

/// The IPv4 embedded in a well-known-prefix (`64:ff9b::/96`) NAT64 address.
fn nat64_embedded_ipv4(addr: Ipv6Addr) -> Option<Ipv4Addr> {
    let o = addr.octets();
    (o[..12] == [0x00, 0x64, 0xff, 0x9b, 0, 0, 0, 0, 0, 0, 0, 0])
        .then(|| Ipv4Addr::new(o[12], o[13], o[14], o[15]))
}

/// The protocol a status request names: always the native one, whatever the
/// session last spoke. A multi-version proxy (Velocity or BungeeCord with
/// ViaVersion) answers with the asker's protocol when it supports it, and
/// the join adopts the answer. Asking as a translated version would join
/// the whole network as it, even where the servers behind the proxy accept
/// only older ones ("Incompatible client! Please use 1.7.2-26.3"). A plain
/// server answers with its own protocol, so a 26.4-only server is still
/// joined as 26.4.
pub fn status_protocol() -> i32 {
    pomme_protocol::version::NATIVE.protocol
}

/// Fetch `server`'s status response, returning the still-open connection for
/// a follow-up latency ping. Shared by the server-list ping and join-time
/// wire-version negotiation.
pub async fn request_status(server: &ServerAddr) -> Result<(ServerStatus, Conn), String> {
    let mut conn = connect(server, ClientIntent::Status)
        .await
        .map_err(|e| e.to_string())?;
    conn.writer
        .write(&status::encode_status_request())
        .await
        .map_err(|e| format!("Status request failed: {e}"))?;
    match read_status(&mut conn).await {
        Ok(StatusPacket::Response(status)) => Ok((status, conn)),
        Ok(StatusPacket::Pong(_)) => Err("Unexpected packet".into()),
        Err(e) => Err(format!("Read failed: {e}")),
    }
}

/// The next status packet from the server.
pub async fn read_status(conn: &mut Conn) -> Result<StatusPacket, String> {
    let frame = conn.reader.read().await.map_err(|e| e.to_string())?;
    status::read_frame(&frame).map_err(|e| e.to_string())
}

/// Opens the handshake, naming the protocol this session speaks; a status
/// request names [`status_protocol`] instead.
pub async fn send_intention(
    conn: &mut Conn,
    host: &str,
    port: u16,
    intent: ClientIntent,
) -> std::io::Result<()> {
    let intention = Intention {
        protocol_version: match intent {
            ClientIntent::Status => status_protocol(),
            ClientIntent::Login | ClientIntent::Transfer => {
                eternal_core::version::session_protocol()
            }
        },
        host: host.to_owned(),
        port,
        intent,
    };
    conn.writer.write(&intention.encode()).await
}

#[derive(Debug, Error)]
pub enum ConnectError {
    #[error("{0}")]
    Resolve(ResolveError),
    /// No candidate accepted a socket, or the handshake could not be sent.
    #[error("{0}")]
    Io(std::io::Error),
}

/// Resolve `server` and open a handshake-stage connection with the given intent
/// to the first reachable candidate (IPv4 first). Shared by the join and ping
/// paths.
pub async fn connect(server: &ServerAddr, intent: ClientIntent) -> Result<Conn, ConnectError> {
    let stream = open_stream(server).await?;
    handshake(stream, server, intent).await
}

/// Sends the handshake over a stream [`open_stream`] opened.
pub async fn handshake(
    stream: TcpStream,
    server: &ServerAddr,
    intent: ClientIntent,
) -> Result<Conn, ConnectError> {
    let mut conn = Conn::from_tcp(stream);
    let (host, port) = intent_host(server, intent);
    send_intention(&mut conn, &host, port, intent)
        .await
        .map_err(ConnectError::Io)?;
    Ok(conn)
}

/// Eternal: how long a connect attempt runs alone before the next candidate
/// starts alongside it (RFC 8305 "Happy Eyeballs"), rather than waiting out
/// a dead address's full timeout first.
const ATTEMPT_STAGGER: Duration = Duration::from_millis(150);
/// Target OS TCP socket buffer size (256 KiB) so high-latency connections ramp
/// chunk downloads immediately without stalling on small default windows.
const SOCKET_BUF_BYTES: u32 = 256 * 1024;

/// A TCP connection to the first of `server`'s candidates that answers,
/// attempts staggered by [`ATTEMPT_STAGGER`] and each bounded by 5s.
pub async fn open_stream(server: &ServerAddr) -> Result<TcpStream, ConnectError> {
    let candidates = resolve_candidates(server)
        .await
        .map_err(ConnectError::Resolve)?;
    let result = race_connect(&candidates).await;
    if result.is_err() {
        forget_resolved(server);
    }
    let (stream, addr) = result.map_err(ConnectError::Io)?;
    let _ = stream.set_nodelay(true);
    tracing::info!("Connecting to {} (resolved: {addr})...", server.host);
    Ok(stream)
}

async fn connect_tuned(addr: SocketAddr) -> std::io::Result<TcpStream> {
    let socket = match addr {
        SocketAddr::V4(_) => tokio::net::TcpSocket::new_v4()?,
        SocketAddr::V6(_) => tokio::net::TcpSocket::new_v6()?,
    };
    let _ = socket.set_nodelay(true);
    let _ = socket.set_keepalive(true);
    let _ = socket.set_recv_buffer_size(SOCKET_BUF_BYTES);
    let _ = socket.set_send_buffer_size(SOCKET_BUF_BYTES);
    socket.connect(addr).await
}

/// One address's connect attempt.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

async fn race_connect(candidates: &[SocketAddr]) -> std::io::Result<(TcpStream, SocketAddr)> {
    // Dropped on return, which aborts the attempts still running.
    let mut attempts = tokio::task::JoinSet::new();
    for (i, &addr) in candidates.iter().enumerate() {
        attempts.spawn(async move {
            tokio::time::sleep(ATTEMPT_STAGGER * i as u32).await;
            let result =
                // Eternal: vanilla waits 30 s. 5 s gave up before the second
                // SYN retry on Windows (~3 s, then ~9 s), so lossy Wi-Fi,
                // hotspots and anti-DDoS front ends that drop the first one
                // failed where vanilla connects.
                match tokio::time::timeout(CONNECT_TIMEOUT, connect_tuned(addr)).await {
                    Ok(result) => result,
                    Err(_) => Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "connect timed out",
                    )),
                };
            (addr, result)
        });
    }
    let mut last_err = std::io::Error::new(std::io::ErrorKind::NotFound, "no addresses resolved");
    while let Some(joined) = attempts.join_next().await {
        let Ok((addr, result)) = joined else { continue };
        match result {
            Ok(stream) => return Ok((stream, addr)),
            Err(e) => {
                tracing::warn!("Connect to {addr} failed: {e}");
                last_err = e;
            }
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handshake_names_the_srv_target_with_the_typed_address() {
        let _guard = eternal_core::version::session_test_lock();
        eternal_core::version::set_session_protocol(778);
        let typed = ServerAddr {
            host: "Play.Example.com".into(),
            port: 25565,
        };
        // No redirect: the typed name, nothing added.
        assert_eq!(
            intent_host(&typed, ClientIntent::Login),
            ("Play.Example.com".into(), 25565)
        );
        SRV_NAMES.lock().unwrap().insert(
            ("play.example.com".into(), 25565),
            ServerAddr {
                host: "node4.host.net.".into(),
                port: 30001,
            },
        );
        assert_eq!(
            intent_host(&typed, ClientIntent::Login),
            ("node4.host.net.?_o=Play.Example.com%3A25565".into(), 30001)
        );
        // A transfer's properties ride along once, escaped as Java's
        // URLEncoder does; an empty value is the key alone.
        set_transfer_properties(
            "play.example.com",
            25565,
            vec![
                ("room id".into(), "a&b=c".into()),
                ("flag".into(), String::new()),
            ],
        );
        assert_eq!(
            intent_host(&typed, ClientIntent::Transfer).0,
            "node4.host.net.?room+id=a%26b%3Dc&flag&_o=Play.Example.com%3A25565"
        );
        assert_eq!(
            intent_host(&typed, ClientIntent::Transfer).0,
            "node4.host.net.?_o=Play.Example.com%3A25565"
        );
        // Before 26.4 the bare target.
        eternal_core::version::set_session_protocol(774);
        assert_eq!(
            intent_host(&typed, ClientIntent::Login),
            ("node4.host.net.".into(), 30001)
        );
        SRV_NAMES.lock().unwrap().clear();
        eternal_core::version::clear_session_protocol();
    }

    /// A dead first candidate (a blackholed address, or one refused at once)
    /// costs the stagger, not its full timeout.
    #[tokio::test]
    async fn a_dead_candidate_does_not_hold_up_a_live_one() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let live = listener.local_addr().unwrap();
        let dead: SocketAddr = "10.255.255.1:25565".parse().unwrap();
        let started = std::time::Instant::now();
        let (_, addr) = race_connect(&[dead, live]).await.unwrap();
        assert_eq!(addr, live);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn every_candidate_failing_is_an_error() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let closed = listener.local_addr().unwrap();
        drop(listener);
        assert!(race_connect(&[closed]).await.is_err());
        assert!(race_connect(&[]).await.is_err());
    }

    #[tokio::test]
    async fn a_resolution_is_reused() {
        let server = ServerAddr {
            host: "127.0.0.1".into(),
            port: 25565,
        };
        let first = resolve_candidates(&server).await.unwrap();
        assert!(
            RESOLVED
                .lock()
                .unwrap()
                .contains_key(&("127.0.0.1".into(), 25565))
        );
        assert_eq!(resolve_candidates(&server).await.unwrap(), first);
        forget_resolved(&server);
        assert!(
            !RESOLVED
                .lock()
                .unwrap()
                .contains_key(&("127.0.0.1".into(), 25565))
        );
    }
}
