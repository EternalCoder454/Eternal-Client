//! Eternal: an end-to-end check of the world sharing bridges against a real
//! `eternal-relay` (the `eternal-services` repository). It plays the friends
//! server's part, signing tickets with a fixed key, so no sign-in is needed.
//!
//! ```text
//! cargo run -p eternal-client-core --example relay_e2e -- key
//!     # prints the public key for `eternal-relay --ticket-key`
//! cargo run -p eternal-client-core --example relay_e2e -- <relay addr> <server port> <guest port>
//!     # hosts the server on <server port> through the relay; a game
//!     # joining 127.0.0.1:<guest port> arrives there as a guest would
//! ```

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::SigningKey;
use eternal_client_core::friends::relay_bridge::{self, TicketSource};
use eternal_friends_proto::sign::{hex, sign};
use eternal_friends_proto::{RelayRole, RelayTicket};

fn key() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32])
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("key") {
        println!("{}", hex(key().verifying_key().as_bytes()));
        return;
    }
    let [relay, server_port, guest_port] = &args[..] else {
        eprintln!("usage: relay_e2e key | <relay addr> <server port> <guest port>");
        std::process::exit(2);
    };
    let server_port: u16 = server_port.parse().unwrap();
    let room_id = format!("{:032x}", rand::random::<u128>());
    let host_ticket = sign(
        &key(),
        RelayTicket {
            room_id: room_id.clone(),
            user_uuid: "00000000-0000-0000-0000-000000000001".into(),
            role: RelayRole::Host { max_guests: 7 },
            expires_at: now() + 3600,
        },
    );
    let relay_conn = relay_bridge::connect(relay, &host_ticket).await.unwrap();
    let guests = Arc::new(AtomicUsize::new(0));
    {
        let guests = Arc::clone(&guests);
        tokio::spawn(async move {
            let shown = Arc::clone(&guests);
            let result = relay_bridge::host(
                relay_conn,
                server_port,
                guests,
                Arc::new(move || println!("guests: {}", shown.load(Ordering::Relaxed))),
            )
            .await;
            println!("host bridge ended: {result:?}");
        });
    }
    // The relay takes each ticket once; a fresh expiry makes a fresh one.
    let issued = Arc::new(AtomicU64::new(0));
    let tickets: TicketSource = {
        let relay = relay.clone();
        let room_id = room_id.clone();
        Arc::new(move || {
            let n = issued.fetch_add(1, Ordering::Relaxed);
            let ticket = sign(
                &key(),
                RelayTicket {
                    room_id: room_id.clone(),
                    user_uuid: "00000000-0000-0000-0000-000000000002".into(),
                    role: RelayRole::Guest,
                    expires_at: now() + 60 + n,
                },
            );
            println!("guest ticket {n}");
            let relay = relay.clone();
            Box::pin(async move { Ok((relay, ticket)) })
        })
    };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", guest_port.parse::<u16>().unwrap()))
        .await
        .unwrap();
    println!("READY room {room_id}");
    relay_bridge::guest(listener, tickets).await;
}
