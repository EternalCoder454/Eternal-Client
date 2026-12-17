//! Eternal: direct P2P candidate discovery, RFC 5389 STUN reflexive address
//! discovery, and UDP hole-punching primitives for shared singleplayer worlds.
//!
//! Goal: connect friends directly (LAN IPv4, global IPv6, or hole-punched UDP)
//! whenever NAT allows it, falling back to `eternal-relay` only when both peers
//! sit behind restrictive symmetric NATs. Pure Rust + `tokio::net::UdpSocket`,
//! zero extra external crates, and 100% transparent to the vanilla Minecraft
//! TCP protocol carried inside.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;

/// RFC 5389 magic cookie (`0x2112A442`).
const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;
const STUN_BINDING_REQUEST: u16 = 0x0001;
const STUN_BINDING_SUCCESS: u16 = 0x0101;
const STUN_ATTR_MAPPED_ADDRESS: u16 = 0x0001;
const STUN_ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;

/// Default public STUN endpoints used for reflexive address discovery.
pub const DEFAULT_STUN_SERVERS: &[&str] = &["stun.cloudflare.com:3478", "stun.l.google.com:19302"];

/// How a peer's NAT maps outbound UDP sockets, inferred by probing two STUN
/// servers from the same local UDP socket.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NatMapping {
    /// Same external port observed from two distinct STUN servers — UDP hole
    /// punching succeeds against any non-symmetric peer (and often even
    /// against one symmetric peer).
    EndpointIndependent,
    /// External port changed per destination — requires relay fallback when
    /// paired with another symmetric NAT.
    AddressOrPortDependent,
    /// Only one STUN server answered or STUN was unreachable.
    #[default]
    Unknown,
}

/// Discovered direct-connect candidates for a host's shared world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirectCandidates {
    /// Routable global IPv6 socket address (highest priority for direct TCP —
    /// bypasses IPv4 NAT entirely).
    pub ipv6: Option<SocketAddr>,
    /// Local LAN IPv4 address (fast shortcut when host and guest share a LAN).
    pub lan_ipv4: Option<SocketAddr>,
    /// Reflexive public UDP address observed via STUN (for UDP hole punching).
    pub stun_udp: Option<SocketAddr>,
    /// Observed NAT mapping behavior.
    pub nat: NatMapping,
}

impl DirectCandidates {
    /// Ordered TCP direct-connect candidates: global IPv6 first (no IPv4 NAT),
    /// then LAN IPv4.
    #[must_use]
    pub fn tcp_targets(&self) -> Vec<SocketAddr> {
        let mut out = Vec::with_capacity(2);
        if let Some(v6) = self.ipv6 {
            out.push(v6);
        }
        if let Some(v4) = self.lan_ipv4 {
            out.push(v4);
        }
        out
    }
}

/// Probes the OS routing table via unconnected UDP `connect()` (sends zero
/// packets) to discover this host's active global IPv6 unicast address and LAN
/// IPv4 address for direct TCP sharing on `local_port`.
#[must_use]
pub fn discover_local_tcp_candidates(local_port: u16) -> (Option<SocketAddr>, Option<SocketAddr>) {
    let ipv6 = probe_route_ip("[2606:4700:4700::1111]:443").and_then(|ip| match ip {
        IpAddr::V6(v6) if is_global_unicast_v6(v6) => {
            Some(SocketAddr::new(IpAddr::V6(v6), local_port))
        }
        _ => None,
    });
    let lan_ipv4 = probe_route_ip("1.1.1.1:443").and_then(|ip| match ip {
        IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_unspecified() => {
            Some(SocketAddr::new(IpAddr::V4(v4), local_port))
        }
        _ => None,
    });
    (ipv6, lan_ipv4)
}

fn probe_route_ip(remote: &str) -> Option<IpAddr> {
    let target: SocketAddr = remote.parse().ok()?;
    let bind_addr = match target {
        SocketAddr::V4(_) => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
        SocketAddr::V6(_) => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
    };
    let sock = std::net::UdpSocket::bind(bind_addr).ok()?;
    sock.connect(target).ok()?;
    Some(sock.local_addr().ok()?.ip())
}

const fn is_global_unicast_v6(ip: Ipv6Addr) -> bool {
    let seg0 = ip.segments()[0];
    // Exclude ::, ::1, link-local (fe80::/10), unique-local (fc00::/7),
    // multicast (ff00::/8).
    !ip.is_unspecified()
        && !ip.is_loopback()
        && (seg0 & 0xffc0) != 0xfe80
        && (seg0 & 0xfe00) != 0xfc00
        && (seg0 & 0xff00) != 0xff00
}

/// Builds a 20-byte RFC 5389 STUN Binding Request with the given 96-bit
/// transaction ID.
#[must_use]
pub fn build_stun_binding_request(tx_id: [u8; 12]) -> [u8; 20] {
    let mut pkt = [0u8; 20];
    pkt[0..2].copy_from_slice(&STUN_BINDING_REQUEST.to_be_bytes());
    // Message length = 0 (no attributes).
    pkt[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
    pkt[8..20].copy_from_slice(&tx_id);
    pkt
}

/// Parses an RFC 5389 STUN Binding Success Response, extracting
/// `XOR-MAPPED-ADDRESS` (preferred) or `MAPPED-ADDRESS` (fallback) for both
/// IPv4 and IPv6.
#[must_use]
pub fn parse_stun_binding_response(buf: &[u8], expected_tx: &[u8; 12]) -> Option<SocketAddr> {
    if buf.len() < 20 {
        return None;
    }
    let msg_type = u16::from_be_bytes([buf[0], buf[1]]);
    let msg_len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
    let cookie = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if msg_type != STUN_BINDING_SUCCESS
        || cookie != STUN_MAGIC_COOKIE
        || &buf[8..20] != expected_tx
        || 20 + msg_len > buf.len()
    {
        return None;
    }

    let mut pos = 20;
    let end = 20 + msg_len;
    let mut fallback_mapped = None;

    while pos + 4 <= end {
        let attr_type = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let attr_len = u16::from_be_bytes([buf[pos + 2], buf[pos + 3]]) as usize;
        pos += 4;
        if pos + attr_len > end {
            break;
        }
        let val = &buf[pos..pos + attr_len];
        match attr_type {
            STUN_ATTR_XOR_MAPPED_ADDRESS => {
                if let Some(addr) = parse_xor_mapped(val, expected_tx) {
                    return Some(addr);
                }
            }
            STUN_ATTR_MAPPED_ADDRESS if fallback_mapped.is_none() => {
                fallback_mapped = parse_mapped(val);
            }
            _ => {}
        }
        // STUN attributes are padded to 4-byte boundaries.
        pos += (attr_len + 3) & !3;
    }

    fallback_mapped
}

fn parse_xor_mapped(val: &[u8], tx_id: &[u8; 12]) -> Option<SocketAddr> {
    if val.len() < 4 {
        return None;
    }
    let family = val[1];
    let xport = u16::from_be_bytes([val[2], val[3]]) ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
    match family {
        0x01 if val.len() >= 8 => {
            let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
            let ip = Ipv4Addr::new(
                val[4] ^ cookie[0],
                val[5] ^ cookie[1],
                val[6] ^ cookie[2],
                val[7] ^ cookie[3],
            );
            Some(SocketAddr::new(IpAddr::V4(ip), xport))
        }
        0x02 if val.len() >= 20 => {
            let mut mask = [0u8; 16];
            mask[0..4].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
            mask[4..16].copy_from_slice(tx_id);
            let mut octets = [0u8; 16];
            for i in 0..16 {
                octets[i] = val[4 + i] ^ mask[i];
            }
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), xport))
        }
        _ => None,
    }
}

fn parse_mapped(val: &[u8]) -> Option<SocketAddr> {
    if val.len() < 4 {
        return None;
    }
    let family = val[1];
    let port = u16::from_be_bytes([val[2], val[3]]);
    match family {
        0x01 if val.len() >= 8 => Some(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(val[4], val[5], val[6], val[7])),
            port,
        )),
        0x02 if val.len() >= 20 => {
            let octets: [u8; 16] = val[4..20].try_into().ok()?;
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port))
        }
        _ => None,
    }
}

/// Sends a STUN Binding Request from `socket` to `server`, retrying briefly up
/// to `timeout`, and returns the reflexive public `SocketAddr`.
pub async fn stun_discover(
    socket: &UdpSocket,
    server: SocketAddr,
    timeout: Duration,
) -> Option<SocketAddr> {
    let mut tx_id = [0u8; 12];
    for b in &mut tx_id {
        *b = fastrand::u8(..);
    }
    let req = build_stun_binding_request(tx_id);
    let mut buf = [0u8; 512];
    let deadline = tokio::time::Instant::now() + timeout;

    for attempt in 0..3 {
        if socket.send_to(&req, server).await.is_err() {
            return None;
        }
        let wait = Duration::from_millis(150 * (attempt + 1))
            .min(deadline.saturating_duration_since(tokio::time::Instant::now()));
        if wait.is_zero() {
            break;
        }
        if let Ok(Ok((n, _from))) = tokio::time::timeout(wait, socket.recv_from(&mut buf)).await
            && let Some(mapped) = parse_stun_binding_response(&buf[..n], &tx_id)
        {
            return Some(mapped);
        }
    }
    None
}

/// Probes up to two STUN servers from the same UDP socket to discover both the
/// external reflexive `SocketAddr` and whether the local NAT uses endpoint-
/// independent mapping (punchable) or symmetric mapping.
pub async fn discover_nat_mapping(
    socket: &UdpSocket,
    servers: &[SocketAddr],
    timeout: Duration,
) -> (Option<SocketAddr>, NatMapping) {
    let Some(&first_srv) = servers.first() else {
        return (None, NatMapping::Unknown);
    };
    let Some(first) = stun_discover(socket, first_srv, timeout).await else {
        return (None, NatMapping::Unknown);
    };
    let Some(&second_srv) = servers.get(1) else {
        return (Some(first), NatMapping::Unknown);
    };
    let Some(second) = stun_discover(socket, second_srv, timeout).await else {
        return (Some(first), NatMapping::Unknown);
    };
    let nat = if first == second {
        NatMapping::EndpointIndependent
    } else {
        NatMapping::AddressOrPortDependent
    };
    (Some(first), nat)
}

const PUNCH_MAGIC: &[u8; 8] = b"ETRNPNCH";

/// Performs simultaneous UDP hole punching toward `peer` using a shared
/// 16-byte room/session `nonce`. Returns the confirmed peer address once a
/// matching probe arrives, or `None` when `timeout` expires (caller then falls
/// back to `eternal-relay`).
pub async fn punch_udp(
    socket: &UdpSocket,
    peer: SocketAddr,
    nonce: [u8; 16],
    timeout: Duration,
) -> Option<SocketAddr> {
    let mut probe = [0u8; 24];
    probe[..8].copy_from_slice(PUNCH_MAGIC);
    probe[8..24].copy_from_slice(&nonce);

    let mut recv_buf = [0u8; 64];
    let mut interval = tokio::time::interval(Duration::from_millis(80));
    let deadline = tokio::time::Instant::now() + timeout;

    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return None;
        }
        tokio::select! {
            _ = interval.tick() => {
                let _ = socket.send_to(&probe, peer).await;
            }
            res = tokio::time::timeout(remaining, socket.recv_from(&mut recv_buf)) => {
                match res {
                    Ok(Ok((n, from))) if n >= 24 && recv_buf[..24] == probe[..] => {
                        // Send one final confirmation probe so the remote peer unblocks immediately.
                        let _ = socket.send_to(&probe, from).await;
                        return Some(from);
                    }
                    Ok(Ok(_)) => continue,
                    _ => return None,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_xor_mapped_v4(tx_id: [u8; 12], addr: SocketAddr) -> Vec<u8> {
        let SocketAddr::V4(v4) = addr else {
            panic!("expected v4");
        };
        let mut resp = vec![0u8; 20 + 12];
        resp[0..2].copy_from_slice(&STUN_BINDING_SUCCESS.to_be_bytes());
        resp[2..4].copy_from_slice(&12u16.to_be_bytes());
        resp[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        resp[8..20].copy_from_slice(&tx_id);
        // Attribute header: XOR-MAPPED-ADDRESS, len 8
        resp[20..22].copy_from_slice(&STUN_ATTR_XOR_MAPPED_ADDRESS.to_be_bytes());
        resp[22..24].copy_from_slice(&8u16.to_be_bytes());
        resp[24] = 0;
        resp[25] = 0x01; // IPv4
        let xport = v4.port() ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
        resp[26..28].copy_from_slice(&xport.to_be_bytes());
        let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
        let ip = v4.ip().octets();
        for i in 0..4 {
            resp[28 + i] = ip[i] ^ cookie[i];
        }
        resp
    }

    #[tokio::test]
    async fn stun_client_decodes_xor_mapped_address_and_classifies_nat() {
        let srv1 = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let srv2 = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let srv1_addr = srv1.local_addr().unwrap();
        let srv2_addr = srv2.local_addr().unwrap();

        let expected: SocketAddr = "203.0.113.42:51820".parse().unwrap();
        for srv in [srv1, srv2] {
            tokio::spawn(async move {
                let mut buf = [0u8; 64];
                if let Ok((n, from)) = srv.recv_from(&mut buf).await
                    && n >= 20
                {
                    let tx: [u8; 12] = buf[8..20].try_into().unwrap();
                    let resp = encode_xor_mapped_v4(tx, expected);
                    let _ = srv.send_to(&resp, from).await;
                }
            });
        }

        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let (mapped, nat) =
            discover_nat_mapping(&client, &[srv1_addr, srv2_addr], Duration::from_secs(2)).await;
        assert_eq!(mapped, Some(expected));
        assert_eq!(nat, NatMapping::EndpointIndependent);
    }

    #[tokio::test]
    async fn simultaneous_udp_hole_punch_completes_on_loopback() {
        let a = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let b = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let a_addr = a.local_addr().unwrap();
        let b_addr = b.local_addr().unwrap();
        let nonce = [0xAB; 16];

        let (ra, rb) = tokio::join!(
            punch_udp(&a, b_addr, nonce, Duration::from_secs(2)),
            punch_udp(&b, a_addr, nonce, Duration::from_secs(2)),
        );
        assert_eq!(ra, Some(b_addr));
        assert_eq!(rb, Some(a_addr));
    }
}
