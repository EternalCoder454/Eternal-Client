//! Eternal: the client ends of `eternal-relay` (FRIENDS_PLAN.md phase 4),
//! in its wire format (`eternal_friends_proto::relay`).
//!
//! The host keeps one connection to the relay carrying every guest as
//! numbered streams, and opens a plain loopback connection to its world's
//! server for each. A guest's game connects to a loopback port here; each
//! connection made there becomes one relay connection with its own ticket.
//! The Minecraft stream inside is the server's own, encrypted end to end
//! in online mode, so the relay only ever sees ciphertext.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bytes::{Buf, BufMut, Bytes, BytesMut};
use eternal_friends_proto::SignedTicket;
use eternal_friends_proto::relay::{
    CLOSE, DATA, Header, MAX_FRAME, MAX_HELLO, OPEN, PING, PING_SECS, Status,
};
use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::mpsc;

/// How long connecting and the relay's answer to a hello may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Head start given to direct P2P TCP candidates (IPv6 / LAN) before falling
/// back to the relay.
const DIRECT_HEAD_START: Duration = Duration::from_millis(800);
/// Target OS TCP socket buffer size (256 KiB) for relay and direct tunnels.
const TUNNEL_BUF_BYTES: u32 = 256 * 1024;
/// Copy buffer size for guest bidirectional relay streams (8x Tokio's 8 KiB
/// default).
const GUEST_COPY_BUF: usize = 64 * 1024;
/// Slab size for zero-copy frame reads on the multiplexed host connection.
const READ_SLAB_BYTES: usize = 64 * 1024;
/// Maximum queued frames coalesced into a single `write_all` syscall.
const WRITE_BATCH_MAX: usize = 32;
/// Byte ceiling for one coalesced write batch.
const WRITE_BATCH_BYTES: usize = 128 * 1024;

/// Why a relay refused, in words for the chat line.
pub fn refusal(status: Status) -> &'static str {
    match status {
        Status::Ok => "accepted",
        Status::BadTicket => "the relay didn't accept the ticket",
        Status::NoRoom => "the world isn't shared any more",
        Status::RoomFull => "the world is full",
        Status::RoomTaken => "the world is already shared",
        Status::Busy => "the relay is busy, try again later",
    }
}

/// Opens a tuned TCP stream (`TCP_NODELAY`, keepalive, 256 KiB OS buffers).
async fn connect_tuned_addr(addr: SocketAddr) -> std::io::Result<TcpStream> {
    let socket = match addr {
        SocketAddr::V4(_) => TcpSocket::new_v4()?,
        SocketAddr::V6(_) => TcpSocket::new_v6()?,
    };
    let _ = socket.set_nodelay(true);
    let _ = socket.set_keepalive(true);
    let _ = socket.set_recv_buffer_size(TUNNEL_BUF_BYTES);
    let _ = socket.set_send_buffer_size(TUNNEL_BUF_BYTES);
    socket.connect(addr).await
}

/// Connects directly to one of `direct_candidates` (IPv6 / LAN) if reachable
/// quickly, otherwise falls back seamlessly to `eternal-relay`.
pub async fn connect_direct_or_relay(
    direct_candidates: &[SocketAddr],
    relay_addr: &str,
    ticket: &SignedTicket,
) -> Result<(TcpStream, bool), String> {
    if !direct_candidates.is_empty() {
        let mut set = tokio::task::JoinSet::new();
        for (i, &addr) in direct_candidates.iter().enumerate() {
            set.spawn(async move {
                tokio::time::sleep(Duration::from_millis(120 * i as u64)).await;
                connect_tuned_addr(addr).await
            });
        }
        let direct_race = async {
            while let Some(res) = set.join_next().await {
                if let Ok(Ok(stream)) = res {
                    return Some(stream);
                }
            }
            None
        };
        if let Ok(Some(stream)) = tokio::time::timeout(DIRECT_HEAD_START, direct_race).await {
            return Ok((stream, true));
        }
    }
    let relay = connect(relay_addr, ticket).await?;
    Ok((relay, false))
}

/// Connects to the relay and sends the hello: a big-endian `u32` length,
/// then the ticket as JSON; the relay answers one status byte.
pub async fn connect(relay_addr: &str, ticket: &SignedTicket) -> Result<TcpStream, String> {
    let hello = serde_json::to_vec(ticket).map_err(|e| e.to_string())?;
    if hello.len() > MAX_HELLO as usize {
        return Err("the ticket is too large".into());
    }
    let attempt = async {
        let mut addrs: Vec<SocketAddr> = tokio::net::lookup_host(relay_addr)
            .await
            .map_err(|e| format!("couldn't reach the relay: {e}"))?
            .collect();
        // Eternal: IPv4 first, then each further address 250 ms later while
        // the earlier ones still try (Happy Eyeballs). One at a time, a
        // broken IPv6 route (listed first) used the whole timeout.
        addrs.sort_by_key(SocketAddr::is_ipv6);
        let mut attempts = tokio::task::JoinSet::new();
        for (i, addr) in addrs.into_iter().enumerate() {
            attempts.spawn(async move {
                tokio::time::sleep(Duration::from_millis(250) * i as u32).await;
                connect_tuned_addr(addr).await
            });
        }
        let mut last_err = None;
        let mut connected = None;
        while let Some(joined) = attempts.join_next().await {
            match joined {
                Ok(Ok(s)) => {
                    connected = Some(s);
                    break;
                }
                Ok(Err(e)) => last_err = Some(e),
                Err(_) => {}
            }
        }
        drop(attempts);
        let mut socket = connected.ok_or_else(|| {
            format!(
                "couldn't reach the relay: {}",
                last_err
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "no addresses resolved".into())
            )
        })?;
        let mut out = Vec::with_capacity(4 + hello.len());
        out.extend_from_slice(&(hello.len() as u32).to_be_bytes());
        out.extend_from_slice(&hello);
        socket.write_all(&out).await.map_err(|e| e.to_string())?;
        let status = socket.read_u8().await.map_err(|e| e.to_string())?;
        match Status::from_byte(status) {
            Some(Status::Ok) => Ok(socket),
            Some(other) => Err(refusal(other).to_owned()),
            None => Err("the relay answered something unknown".into()),
        }
    };
    tokio::time::timeout(CONNECT_TIMEOUT, attempt)
        .await
        .map_err(|_| "the relay didn't answer".to_owned())?
}

struct OutFrame {
    kind: u8,
    stream: u32,
    data: Bytes,
}

fn push_encoded_frame(dst: &mut BytesMut, f: &OutFrame) {
    dst.put_slice(
        &Header {
            kind: f.kind,
            stream: f.stream,
            len: f.data.len() as u32,
        }
        .encode(),
    );
    dst.put_slice(&f.data);
}

#[cfg(test)]
fn frame(kind: u8, stream: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(Header::SIZE + data.len());
    out.extend_from_slice(
        &Header {
            kind,
            stream,
            len: data.len() as u32,
        }
        .encode(),
    );
    out.extend_from_slice(data);
    out
}

/// The host's side: carries every guest between the relay and the world's
/// server on `local_port` until the relay connection ends. `guests` counts
/// the guests connected, for the presence friends see.
///
/// Uses zero-copy `BytesMut` slab-slicing on read and coalesced write batching
/// (up to 32 frames / 128 KiB per syscall) to cut syscalls and heap churn.
pub async fn host(
    relay: TcpStream,
    local_port: u16,
    guests: Arc<AtomicUsize>,
    on_change: Arc<dyn Fn() + Send + Sync>,
) -> Result<(), String> {
    let (mut reader, mut writer) = relay.into_split();
    let (out_tx, mut out_rx) = mpsc::channel::<OutFrame>(256);
    // Coalesced writer to the relay + keepalive ping.
    let write = tokio::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(PING_SECS / 2));
        ping.tick().await;
        let mut batch = BytesMut::with_capacity(WRITE_BATCH_BYTES);
        loop {
            batch.clear();
            let first = tokio::select! {
                msg = out_rx.recv() => match msg {
                    Some(frame) => frame,
                    None => break,
                },
                _ = ping.tick() => OutFrame {
                    kind: PING,
                    stream: 0,
                    data: Bytes::new(),
                },
            };
            push_encoded_frame(&mut batch, &first);
            let mut count = 1usize;
            while count < WRITE_BATCH_MAX && batch.len() < WRITE_BATCH_BYTES {
                match out_rx.try_recv() {
                    Ok(next) => {
                        push_encoded_frame(&mut batch, &next);
                        count += 1;
                    }
                    Err(_) => break,
                }
            }
            if writer.write_all(&batch).await.is_err() {
                break;
            }
            if batch.capacity() > WRITE_BATCH_BYTES * 2 {
                batch = BytesMut::with_capacity(WRITE_BATCH_BYTES);
            }
        }
    });
    type Streams = Arc<Mutex<HashMap<u32, mpsc::Sender<Bytes>>>>;
    let streams: Streams = Arc::default();
    let count = {
        let guests = Arc::clone(&guests);
        let on_change = Arc::clone(&on_change);
        move |streams: &Streams| {
            guests.store(streams.lock().len(), Ordering::Relaxed);
            on_change();
        }
    };
    let mut read_buf = BytesMut::with_capacity(READ_SLAB_BYTES * 2);
    let result = loop {
        // Parse as many complete frames as are already buffered before reading
        // again.
        while read_buf.len() >= Header::SIZE {
            let hb: [u8; Header::SIZE] = read_buf[..Header::SIZE]
                .try_into()
                .expect("header slice length");
            let h = Header::decode(hb);
            if h.len > MAX_FRAME {
                streams.lock().clear();
                count(&streams);
                write.abort();
                return Err("the relay sent a frame too large".into());
            }
            let total = Header::SIZE + h.len as usize;
            if read_buf.len() < total {
                read_buf.reserve(total - read_buf.len());
                break;
            }
            read_buf.advance(Header::SIZE);
            let data = read_buf.split_to(h.len as usize).freeze();
            match h.kind {
                OPEN => {
                    let id = h.stream;
                    let local = match TcpStream::connect(("127.0.0.1", local_port)).await {
                        Ok(s) => s,
                        Err(e) => {
                            tracing::warn!("Shared world: the server refused a guest: {e}");
                            let _ = out_tx
                                .send(OutFrame {
                                    kind: CLOSE,
                                    stream: id,
                                    data: Bytes::new(),
                                })
                                .await;
                            continue;
                        }
                    };
                    let _ = local.set_nodelay(true);
                    let (mut local_read, mut local_write) = local.into_split();
                    let (tx, mut rx) = mpsc::channel::<Bytes>(256);
                    streams.lock().insert(id, tx);
                    count(&streams);
                    // Relay -> local integrated server (coalesced writes).
                    tokio::spawn(async move {
                        while let Some(first) = rx.recv().await {
                            if local_write.write_all(&first).await.is_err() {
                                break;
                            }
                            while let Ok(more) = rx.try_recv() {
                                if local_write.write_all(&more).await.is_err() {
                                    let _ = local_write.shutdown().await;
                                    return;
                                }
                            }
                        }
                        let _ = local_write.shutdown().await;
                    });
                    // Local integrated server -> relay (zero-copy BytesMut slab
                    // slicing).
                    let out = out_tx.clone();
                    let streams = Arc::clone(&streams);
                    let count = count.clone();
                    tokio::spawn(async move {
                        let mut slab = BytesMut::with_capacity(READ_SLAB_BYTES);
                        loop {
                            if slab.capacity() < MAX_FRAME as usize {
                                slab.reserve(READ_SLAB_BYTES);
                            }
                            let n = match local_read.read_buf(&mut slab).await {
                                Ok(0) | Err(_) => break,
                                Ok(n) => n,
                            };
                            let mut chunk = slab.split_to(n).freeze();
                            while !chunk.is_empty() {
                                let take = chunk.len().min(MAX_FRAME as usize);
                                let piece = chunk.split_to(take);
                                if out
                                    .send(OutFrame {
                                        kind: DATA,
                                        stream: id,
                                        data: piece,
                                    })
                                    .await
                                    .is_err()
                                {
                                    return;
                                }
                            }
                        }
                        if streams.lock().remove(&id).is_some() {
                            let _ = out
                                .send(OutFrame {
                                    kind: CLOSE,
                                    stream: id,
                                    data: Bytes::new(),
                                })
                                .await;
                            count(&streams);
                        }
                    });
                }
                DATA => {
                    let tx = streams.lock().get(&h.stream).cloned();
                    if let Some(tx) = tx
                        && tx.send(data).await.is_err()
                    {
                        streams.lock().remove(&h.stream);
                        count(&streams);
                    }
                }
                CLOSE => {
                    if streams.lock().remove(&h.stream).is_some() {
                        count(&streams);
                    }
                }
                PING => {}
                _ => {
                    streams.lock().clear();
                    count(&streams);
                    write.abort();
                    return Err("the relay sent an unknown frame".into());
                }
            }
        }
        if read_buf.capacity() < READ_SLAB_BYTES {
            read_buf.reserve(READ_SLAB_BYTES);
        }
        match reader.read_buf(&mut read_buf).await {
            Ok(0) => break Err("the relay connection ended: unexpected eof".into()),
            Ok(_) => {}
            Err(e) => break Err(format!("the relay connection ended: {e}")),
        }
    };
    streams.lock().clear();
    count(&streams);
    write.abort();
    result
}

/// Where a guest connection gets its ticket: the relay takes each ticket
/// once, so every connection the game makes (a status ping, the login, a
/// reconnect) asks the friends server for a fresh one.
pub type TicketSource = Arc<
    dyn Fn() -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<(String, SignedTicket), String>> + Send>,
        > + Send
        + Sync,
>;

/// The guest's side: every connection to `listener` is carried to the
/// host's world through the relay, until the listener's task is aborted.
pub async fn guest(listener: TcpListener, tickets: TicketSource) {
    loop {
        let Ok((local, _)) = listener.accept().await else {
            return;
        };
        let tickets = Arc::clone(&tickets);
        tokio::spawn(async move {
            let _ = local.set_nodelay(true);
            let relay = match tickets().await {
                Ok((addr, ticket)) => connect(&addr, &ticket).await,
                Err(e) => Err(e),
            };
            match relay {
                Ok(mut relay) => {
                    let mut local = local;
                    let _ = tokio::io::copy_bidirectional_with_sizes(
                        &mut local,
                        &mut relay,
                        GUEST_COPY_BUF,
                        GUEST_COPY_BUF,
                    )
                    .await;
                }
                Err(e) => tracing::warn!("Shared world: couldn't join through the relay: {e}"),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use eternal_friends_proto::{RelayRole, RelayTicket};

    use super::*;

    fn ticket(role: RelayRole) -> SignedTicket {
        SignedTicket {
            ticket: RelayTicket {
                room_id: "00112233445566778899aabbccddeeff".into(),
                user_uuid: "00000000-0000-0000-0000-000000000001".into(),
                role,
                expires_at: u64::MAX,
            },
            signature: "00".into(),
        }
    }

    async fn read_hello(socket: &mut TcpStream) -> SignedTicket {
        let len = socket.read_u32().await.unwrap();
        let mut buf = vec![0u8; len as usize];
        socket.read_exact(&mut buf).await.unwrap();
        serde_json::from_slice(&buf).unwrap()
    }

    /// A stand-in relay for one room, as `eternal-relay` behaves: the host's
    /// connection gets `OPEN`/`DATA`/`CLOSE` frames, each guest a plain
    /// stream.
    async fn fake_relay(listener: TcpListener) {
        let (mut host, _) = listener.accept().await.unwrap();
        assert!(matches!(
            read_hello(&mut host).await.ticket.role,
            RelayRole::Host { .. }
        ));
        host.write_all(&[Status::Ok as u8]).await.unwrap();
        let (mut host_read, host_write) = host.into_split();
        let host_write = Arc::new(tokio::sync::Mutex::new(host_write));
        let guests: Arc<Mutex<HashMap<u32, mpsc::Sender<Vec<u8>>>>> = Arc::default();
        {
            let guests = Arc::clone(&guests);
            tokio::spawn(async move {
                loop {
                    let mut hb = [0u8; Header::SIZE];
                    if host_read.read_exact(&mut hb).await.is_err() {
                        return;
                    }
                    let h = Header::decode(hb);
                    let mut data = vec![0u8; h.len as usize];
                    host_read.read_exact(&mut data).await.unwrap();
                    if h.kind == DATA {
                        let tx = guests.lock().get(&h.stream).cloned();
                        if let Some(tx) = tx {
                            let _ = tx.send(data).await;
                        }
                    } else if h.kind == CLOSE {
                        guests.lock().remove(&h.stream);
                    }
                }
            });
        }
        let mut next = 1u32;
        loop {
            let (mut guest, _) = listener.accept().await.unwrap();
            assert_eq!(read_hello(&mut guest).await.ticket.role, RelayRole::Guest);
            guest.write_all(&[Status::Ok as u8]).await.unwrap();
            let id = next;
            next += 1;
            let (tx, mut rx) = mpsc::channel::<Vec<u8>>(16);
            guests.lock().insert(id, tx);
            host_write
                .lock()
                .await
                .write_all(&frame(OPEN, id, &[]))
                .await
                .unwrap();
            let (mut guest_read, mut guest_write) = guest.into_split();
            tokio::spawn(async move {
                while let Some(buf) = rx.recv().await {
                    guest_write.write_all(&buf).await.unwrap();
                }
            });
            let host_write = Arc::clone(&host_write);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                loop {
                    match guest_read.read(&mut buf).await {
                        Ok(0) | Err(_) => {
                            let _ = host_write
                                .lock()
                                .await
                                .write_all(&frame(CLOSE, id, &[]))
                                .await;
                            return;
                        }
                        Ok(n) => host_write
                            .lock()
                            .await
                            .write_all(&frame(DATA, id, &buf[..n]))
                            .await
                            .unwrap(),
                    }
                }
            });
        }
    }

    /// The world's server: answers every line with "echo: " and the line.
    async fn echo_server(listener: TcpListener) {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                loop {
                    match s.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            let mut reply = b"echo: ".to_vec();
                            reply.extend_from_slice(&buf[..n]);
                            s.write_all(&reply).await.unwrap();
                        }
                    }
                }
            });
        }
    }

    #[tokio::test]
    async fn two_guests_reach_the_hosts_server_through_the_relay() {
        let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay_addr = relay.local_addr().unwrap().to_string();
        tokio::spawn(fake_relay(relay));
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server_port = server.local_addr().unwrap().port();
        tokio::spawn(echo_server(server));

        let host_conn = connect(&relay_addr, &ticket(RelayRole::Host { max_guests: 8 }))
            .await
            .unwrap();
        let guests = Arc::new(AtomicUsize::new(0));
        tokio::spawn(host(
            host_conn,
            server_port,
            Arc::clone(&guests),
            Arc::new(|| {}),
        ));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let game_port = listener.local_addr().unwrap().port();
        let asked = Arc::new(AtomicUsize::new(0));
        let tickets: TicketSource = {
            let asked = Arc::clone(&asked);
            let relay_addr = relay_addr.clone();
            Arc::new(move || {
                asked.fetch_add(1, Ordering::Relaxed);
                let relay_addr = relay_addr.clone();
                Box::pin(async move { Ok((relay_addr, ticket(RelayRole::Guest))) })
            })
        };
        tokio::spawn(guest(listener, tickets));

        let mut a = TcpStream::connect(("127.0.0.1", game_port)).await.unwrap();
        let mut b = TcpStream::connect(("127.0.0.1", game_port)).await.unwrap();
        for (s, line) in [(&mut a, "first"), (&mut b, "second")] {
            s.write_all(line.as_bytes()).await.unwrap();
            let mut buf = vec![0u8; 64];
            let n = s.read(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], format!("echo: {line}").as_bytes());
        }
        assert_eq!(asked.load(Ordering::Relaxed), 2, "a ticket per connection");
        assert_eq!(guests.load(Ordering::Relaxed), 2);
        drop(a);
        for _ in 0..100 {
            if guests.load(Ordering::Relaxed) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            guests.load(Ordering::Relaxed),
            1,
            "a guest leaving is counted"
        );
    }

    #[tokio::test]
    async fn a_refused_hello_says_why() {
        let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = relay.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let (mut s, _) = relay.accept().await.unwrap();
            let _ = read_hello(&mut s).await;
            s.write_all(&[Status::NoRoom as u8]).await.unwrap();
        });
        let err = connect(&addr, &ticket(RelayRole::Guest)).await.unwrap_err();
        assert_eq!(err, "the world isn't shared any more");
    }
}
