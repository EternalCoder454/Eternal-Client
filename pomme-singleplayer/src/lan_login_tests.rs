//! Eternal: LAN guests against a running world and a mock session server.
//!
//! Two protocol clients dial the LAN listener of a real launched world. The
//! session server is a local socket answering `hasJoined`; no Mojang account
//! or token is involved. Ignored by default because the world generates its
//! spawn area: `cargo test -p pomme-singleplayer --lib -- --ignored lan_login`.

use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{fs, thread};

use aes::Aes128;
use aes::cipher::inout::InOutBuf;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use pomme_protocol::login::{self, LoginPacket, ServerboundLogin};
use pomme_protocol::wire::{write_utf, write_varint};
use rand::Rng;
use rand::rand_core::UnwrapErr;
use rand::rngs::SysRng;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, PublicKey};
use steel_registry::packets::CURRENT_MC_PROTOCOL;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::{
    Difficulty, GameType, GuestLogin, LaunchOptions, Progress, ServerTransport, WorldHandle, launch,
};

type Enc = cfb8::Encryptor<Aes128>;
type Dec = cfb8::Decryptor<Aes128>;

/// A mock `hasJoined`: answers the accounts in `known` with a profile and
/// everything else with 204, and records each query string.
async fn mock_session_server(
    known: Vec<(&'static str, &'static str)>,
    seen: Arc<Mutex<Vec<String>>>,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("mock binds");
    let url = format!(
        "http://{}/session/minecraft/hasJoined",
        listener.local_addr().expect("mock address")
    );
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let known = known.clone();
            let seen = Arc::clone(&seen);
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut chunk = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => request.extend_from_slice(&chunk[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&request).into_owned();
                let target = text.split_whitespace().nth(1).unwrap_or_default();
                let query = target.split_once('?').map_or("", |(_, q)| q).to_owned();
                seen.lock().expect("seen").push(query.clone());
                let name = query
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("username="))
                    .unwrap_or_default();
                let response = match known.iter().find(|(n, _)| *n == name) {
                    Some((name, id)) => {
                        let body = format!(r#"{{"id":"{id}","name":"{name}","properties":[]}}"#);
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    }
                    None => "HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n".to_owned(),
                };
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    url
}

/// A guest's end of the wire, with CFB8 once the key exchange is done.
struct Wire {
    stream: TcpStream,
    enc: Option<Enc>,
    dec: Option<Dec>,
    compressed: bool,
}

impl Wire {
    async fn connect(port: u16) -> Self {
        let stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("the LAN port accepts");
        Self {
            stream,
            enc: None,
            dec: None,
            compressed: false,
        }
    }

    async fn send(&mut self, body: &[u8]) {
        let mut frame = Vec::new();
        write_varint(&mut frame, body.len() as u32);
        frame.extend_from_slice(body);
        if let Some(enc) = &mut self.enc {
            let (blocks, _) = InOutBuf::from(frame.as_mut_slice()).into_chunks();
            enc.encrypt_blocks_inout(blocks);
        }
        self.stream.write_all(&frame).await.expect("send");
    }

    async fn byte(&mut self) -> u8 {
        let mut b = [0u8; 1];
        self.stream.read_exact(&mut b).await.expect("server closed");
        if let Some(dec) = &mut self.dec {
            let (blocks, _) = InOutBuf::from(b.as_mut_slice()).into_chunks();
            dec.decrypt_blocks_inout(blocks);
        }
        b[0]
    }

    async fn frame(&mut self) -> Vec<u8> {
        let mut len = 0usize;
        for shift in (0..35).step_by(7) {
            let b = self.byte().await;
            len |= usize::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                break;
            }
        }
        let mut body = Vec::with_capacity(len);
        for _ in 0..len {
            body.push(self.byte().await);
        }
        body
    }

    async fn packet(&mut self) -> LoginPacket {
        let frame = tokio::time::timeout(Duration::from_secs(20), self.frame())
            .await
            .expect("the server answers");
        let payload = if self.compressed {
            // Skip the uncompressed-length varint (0 for short login packets).
            let mut pos = 0usize;
            while pos < frame.len() {
                let b = frame[pos];
                pos += 1;
                if b & 0x80 == 0 {
                    break;
                }
            }
            &frame[pos..]
        } else {
            &frame[..]
        };
        login::read_frame(payload).expect("a login packet")
    }
}

/// What a guest saw: the profile it was admitted as, or why it was refused.
#[derive(Debug)]
enum Outcome {
    Admitted { name: String, id: u128 },
    Kicked(String),
}

/// Handshake, hello, and the encryption exchange when the server asks for it.
async fn log_in(port: u16, name: &str) -> (Outcome, bool) {
    let mut wire = Wire::connect(port).await;
    let mut intent = vec![0u8]; // handshake: intention
    write_varint(&mut intent, CURRENT_MC_PROTOCOL as u32);
    write_utf(&mut intent, "127.0.0.1");
    intent.extend(port.to_be_bytes());
    write_varint(&mut intent, 2);
    wire.send(&intent).await;
    wire.send(
        &ServerboundLogin::Hello {
            name: name.to_owned(),
            profile_id: 0,
        }
        .encode(),
    )
    .await;

    let mut encrypted = false;
    loop {
        match wire.packet().await {
            LoginPacket::Hello(hello) => {
                encrypted = true;
                assert!(hello.should_authenticate, "online guests are verified");
                let mut random = UnwrapErr(SysRng);
                let mut secret = [0u8; 16];
                random.fill_bytes(&mut secret);
                let public = PublicKey::from_public_key_der(&hello.public_key).expect("DER key");
                let key = public
                    .encrypt(&mut random, Pkcs1v15Encrypt, &secret)
                    .expect("encrypt key");
                let challenge = public
                    .encrypt(&mut random, Pkcs1v15Encrypt, &hello.challenge)
                    .expect("encrypt challenge");
                wire.send(
                    &ServerboundLogin::Key {
                        key,
                        encrypted_challenge: challenge,
                    }
                    .encode(),
                )
                .await;
                wire.enc = Some(Enc::new((&secret).into(), (&secret).into()));
                wire.dec = Some(Dec::new((&secret).into(), (&secret).into()));
            }
            LoginPacket::Finished(done) => {
                return (
                    Outcome::Admitted {
                        name: done.profile.name,
                        id: done.profile.id,
                    },
                    encrypted,
                );
            }
            LoginPacket::Disconnect(reason) => {
                return (Outcome::Kicked(reason.to_string()), encrypted);
            }
            LoginPacket::Compression(threshold) => {
                if threshold >= 0 {
                    wire.compressed = true;
                }
            }
            other => panic!("unexpected login packet {other:?}"),
        }
    }
}

fn open_world(label: &str) -> (WorldHandle, super::PendingWorld, std::path::PathBuf) {
    let path = std::env::temp_dir().join(format!("pomme-lan-login-{}-{label}", std::process::id()));
    fs::create_dir_all(&path).expect("save directory");
    let mut world = super::WorldOptions::default();
    world.superflat = true;
    let mut pending = launch(LaunchOptions {
        save_path: path.clone(),
        seed: 1,
        view_distance: 4,
        simulation_distance: 4,
        game_mode: GameType::Creative,
        difficulty: Difficulty::Peaceful,
        allow_commands: false,
        world,
        server_plugins: Vec::new(),
        // The host never connects here; the guests are what is under test.
        transport: ServerTransport {
            read: Box::new(tokio::io::empty()),
            write: Box::new(tokio::io::sink()),
        },
    });
    let handle = loop {
        match pending.poll() {
            Progress::Starting => thread::sleep(Duration::from_millis(50)),
            Progress::Ready(handle) => break handle,
            Progress::Failed(error) => panic!("the world should open: {error}"),
        }
    };
    (handle, pending, path)
}

#[test]
#[ignore = "generates terrain and writes a world to disk"]
fn lan_login_guests_follow_the_hosts_account() {
    let runtime = tokio::runtime::Runtime::new().expect("test runtime");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mock = runtime.block_on(mock_session_server(
        vec![("Alice", "069a79f444e94726a5befca90e38aaf5")],
        Arc::clone(&seen),
    ));
    let (world, pending, path) = open_world("guests");

    // A signed-in host: encryption and hasJoined.
    let port = world
        .open_lan_as(
            0,
            "test",
            GuestLogin {
                online: true,
                auth_server: Some(mock),
                compression: Some(steel_core::config::CompressionInfo::default()),
            },
        )
        .expect("opens to LAN");

    let (alice, encrypted) = runtime.block_on(log_in(port, "Alice"));
    assert!(encrypted);
    match alice {
        Outcome::Admitted { name, id } => {
            assert_eq!(name, "Alice");
            assert_eq!(
                id, 0x069a_79f4_44e9_4726_a5be_fca9_0e38_aaf5,
                "the mock's UUID"
            );
        }
        other => panic!("a verified guest is admitted, got {other:?}"),
    }

    let (mallory, encrypted) = runtime.block_on(log_in(port, "Mallory"));
    assert!(encrypted);
    match mallory {
        Outcome::Kicked(reason) => assert!(
            reason.contains("multiplayer.disconnect.unverified_username"),
            "vanilla's message, got {reason}"
        ),
        other => panic!("a guest the session server rejects is kicked, got {other:?}"),
    }
    let queries = seen.lock().expect("seen").clone();
    assert!(
        queries
            .iter()
            .any(|q| q.contains("username=Alice") && q.contains("serverId=")),
        "hasJoined was asked with a server hash: {queries:?}"
    );

    // An offline host: guests are not verified or encrypted.
    world.close_lan();
    thread::sleep(Duration::from_millis(500));
    let port = world
        .open_lan_as(0, "test", GuestLogin::default())
        .expect("reopens to LAN");
    let (bob, encrypted) = runtime.block_on(log_in(port, "Bob"));
    assert!(!encrypted);
    match bob {
        Outcome::Admitted { name, id } => {
            assert_eq!(name, "Bob");
            assert_eq!(id, steel_login::offline_uuid("Bob").as_u128());
        }
        other => panic!("an offline guest is admitted, got {other:?}"),
    }

    drop(world);
    drop(pending);
    let _ = fs::remove_dir_all(path);
}
