use crossbeam_channel::Sender;
use eternal_game::dialog::DialogRegistry;
use eternal_text::chat_component::ComponentText;
use eternal_world::block::BlockStateTable;
use pomme_protocol::configuration::{ConfigPacket, ServerboundConfig};
use pomme_protocol::lifecycle::LifecyclePacket;
use pomme_protocol::login::{self, LoginPacket, ServerboundLogin};
use pomme_protocol::serverbound::GamePacket;
use pomme_protocol::status::ClientIntent;
use pomme_protocol::tags::Tags;
use pomme_protocol::{Direction, PacketTable, Phase};
use thiserror::Error;
use tokio::sync::mpsc;

use super::NetworkEvent;
use super::address::ServerAddr;
use super::chat::ChatPacketError;
use super::chat_security::{ChatSender, ProfileKeyPair};
use super::config_wire::{ConfigFrame, Registries};
use super::conn::{Conn, MemoryEnd, RawWriter};
use super::handler::{handle_raw_game_packet, send_ordered};
use super::sender::{Outbound, PacketSender};

#[derive(Error, Debug)]
pub enum ConnectionError {
    #[error("invalid server address: {0}")]
    InvalidAddress(String),

    #[error("connection failed: {0}")]
    Connect(std::io::Error),

    #[error("packet read error: {0}")]
    Read(#[from] super::frame::FrameError),

    #[error("packet read error: {0}")]
    Decode(#[from] pomme_protocol::codec::DecodeError),

    #[error("packet write error: {0}")]
    Write(#[from] std::io::Error),

    #[error("authentication failed: {0}")]
    Auth(String),

    #[error("disconnected by server: {0}")]
    Disconnected(String),

    #[error("encryption failed: {0}")]
    Encryption(String),

    /// A client-side disconnect with a vanilla translation key.
    #[error("{}", eternal_text::lang::translate(.0).unwrap_or(.0))]
    ClientDisconnect(&'static str),

    #[error("joining {0} servers is not supported yet")]
    Unjoinable(String),

    /// Eternal: a singleplayer world's server failed to start.
    #[error("{0}")]
    LocalServer(String),

    /// Eternal: the server sent `transfer`; not a failure, the app joins
    /// the new address.
    #[error("transferred to {host}:{port}")]
    Transfer { host: String, port: u16 },
}

impl From<super::resolve::ConnectError> for ConnectionError {
    fn from(e: super::resolve::ConnectError) -> Self {
        use super::resolve::ConnectError;
        match e {
            ConnectError::Resolve(e) => Self::InvalidAddress(e.to_string()),
            ConnectError::Io(e) => Self::Connect(e),
        }
    }
}

pub enum Transport {
    Remote {
        server: String,
        /// The server's protocol from an earlier server-list ping, when joining
        /// from the list; saves `negotiate_wire_version` its status probe.
        protocol: Option<i32>,
    },
    /// An integrated server in this process, reached over an in-memory pipe.
    Memory {
        end: MemoryEnd,
        /// The protocol that server speaks.
        protocol: i32,
    },
    /// Eternal: a singleplayer world's downloaded server, in its own
    /// process on this machine; connected to once it reports its port.
    Local {
        ready: tokio::sync::oneshot::Receiver<Result<u16, String>>,
    },
}

pub struct ConnectArgs {
    pub transport: Transport,
    pub username: String,
    pub uuid: uuid::Uuid,
    pub access_token: Option<String>,
    pub view_distance: u8,
    pub chat_options: eternal_game::client_options::ChatOptions,
    pub skin_options: eternal_game::client_options::SkinOptions,
    /// Eternal: a transfer's cookies; empty for a fresh connect.
    pub cookies: super::cookies::Cookies,
    /// Eternal: the handshake's intent is `Transfer`, not `Login`.
    pub transferred: bool,
}

pub struct ConnectionHandle {
    pub event_rx: crossbeam_channel::Receiver<NetworkEvent>,
    pub packet_tx: PacketSender,
    pub task: tokio::task::JoinHandle<()>,
}

impl Drop for ConnectionHandle {
    fn drop(&mut self) {
        self.task.abort();
        // The session is over: restore the launched version's wire protocol.
        eternal_core::version::clear_session_protocol();
    }
}

/// Eternal: the server the last remote connection went to.
static LAST_SERVER: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// The server the last remote connection went to (empty before one).
pub fn last_server() -> String {
    LAST_SERVER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

pub fn spawn_connection(rt: &tokio::runtime::Runtime, args: ConnectArgs) -> ConnectionHandle {
    // Eternal: for the F3 screen's network card and Hypixel checks.
    if let Transport::Remote { server, .. } = &args.transport {
        *LAST_SERVER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = server.clone();
    }
    // Eternal: voice chat forgets the last session and notes where this one
    // goes.
    crate::voice::on_connect(&args.transport);
    // Eternal: one unbounded FIFO, so the network task never waits on the game
    // thread (a stall there would leave keep-alives unanswered). Chunk flow is
    // paced by counting queued columns (`level_shape`), not by blocking.
    super::level_shape::reset_backlog();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let (packet_tx, packet_rx) = mpsc::unbounded_channel::<Outbound>();
    let game_packet_tx = packet_tx.clone();
    let packet_tx = PacketSender::new(packet_tx);
    let cookies = args.cookies.clone();
    let task = rt.spawn(async move {
        if let Err(e) = connect_to_server(args, event_tx.clone(), game_packet_tx, packet_rx).await {
            if let ConnectionError::Transfer { host, port } = e {
                tracing::info!("Transferring to {host}:{port}");
                send_ordered(
                    &event_tx,
                    NetworkEvent::Transfer {
                        host,
                        port,
                        cookies,
                    },
                );
                return;
            }
            tracing::error!("Network error: {e}");
            let reason = friendly_error_reason(&e);
            send_ordered(&event_tx, NetworkEvent::Disconnected { reason });
        }
    });
    ConnectionHandle {
        event_rx,
        packet_tx,
        task,
    }
}

pub async fn connect_to_server(
    args: ConnectArgs,
    event_tx: Sender<NetworkEvent>,
    game_packet_tx: mpsc::UnboundedSender<Outbound>,
    mut game_packet_rx: mpsc::UnboundedReceiver<Outbound>,
) -> Result<(), ConnectionError> {
    let ConnectArgs {
        transport,
        username,
        uuid,
        access_token,
        view_distance,
        chat_options,
        skin_options,
        cookies,
        transferred,
    } = args;
    let intent = if transferred {
        ClientIntent::Transfer
    } else {
        ClientIntent::Login
    };
    // Signed chat needs Mojang's keys settled before the first player list.
    super::chat_security::ProfileKeyServices::wait_loaded(std::time::Duration::from_secs(5)).await;

    // Eternal: a local server's port, once it's up, is a remote address
    // like any other.
    let transport = match transport {
        Transport::Local { ready } => {
            let port = ready
                .await
                .map_err(|_| ConnectionError::LocalServer("The world's server stopped".into()))?
                .map_err(ConnectionError::LocalServer)?;
            Transport::Remote {
                server: format!("127.0.0.1:{port}"),
                protocol: None,
            }
        }
        other => other,
    };
    let (mut conn, wire) = match transport {
        Transport::Local { .. } => unreachable!("resolved above"),
        Transport::Remote { server, protocol } => {
            let server_addr = ServerAddr::parse(&server)
                .ok_or_else(|| ConnectionError::InvalidAddress(server.clone()))?;
            // Eternal: the session server's connection opens now, so its
            // TLS is done by the time the server asks for the join.
            if access_token.is_some() {
                super::session::warm();
            }
            // Eternal: resolved once for both connections below, then the
            // login connection opens while the version probe runs instead
            // of after it.
            let _ = super::resolve::resolve_candidates(&server_addr).await;
            // Eternal: what the server last asked for (`protocol_hint`)
            // outranks a list ping, and skips the probe.
            super::protocol_hint::begin_join(&server, transferred);
            let known = super::protocol_hint::preferred(&server)
                .or(protocol)
                .or_else(|| remembered_protocol(&server_addr));
            let (wire, stream) = tokio::join!(
                negotiate_wire_version(&server_addr, known),
                super::resolve::open_stream(&server_addr),
            );
            let wire = wire?;
            select_block_protocol(&event_tx, wire);
            let stream = stream?;
            // Eternal: voice chat goes where the game went (after SRV and
            // DNS), as SVC and Plasmo do with an empty voice host.
            if let Ok(peer) = stream.peer_addr() {
                crate::voice::set_game_ip(peer.ip());
            }
            (
                super::resolve::handshake(stream, &server_addr, intent).await?,
                wire,
            )
        }
        Transport::Memory { end, protocol } => {
            // The integrated server's protocol is known, so there is nothing
            // to probe; one other than native is translated like a remote
            // server's.
            adopt_wire_protocol(protocol);
            select_block_protocol(&event_tx, protocol);
            let mut conn = Conn::from_memory(end);
            super::resolve::send_intention(&mut conn, "localhost", 0, intent).await?;
            (conn, protocol)
        }
    };

    conn.translation =
        super::translate::TranslationSession::for_protocol(wire).map(std::sync::Arc::new);
    conn.cookies = cookies;

    let frame = ServerboundLogin::Hello {
        name: username.clone(),
        profile_id: uuid.as_u128(),
    }
    .encode();
    let frame = match conn.translation.as_deref() {
        Some(t) => t.translate_outbound_login_frame(frame),
        None => frame,
    };
    conn.writer.write(&frame).await?;

    tracing::info!("Sent login hello as {username} ({uuid})");
    if access_token.is_none() {
        tracing::warn!(
            "Connecting offline (no access token). The server keys op/permissions to the \
             authenticated account, so op-only commands like /time may return \"Unknown command\" \
             under this offline identity."
        );
    }

    let login = if eternal_core::version::session_protocol() == LOGIN_778 {
        login_sequence_778(&mut conn, &username, &uuid, access_token.as_deref()).await?
    } else {
        LoginOutcome {
            profile_id: login_sequence(&mut conn, &uuid, access_token.as_deref()).await?,
            outbound_threshold: None,
        }
    };
    let profile_id = login.profile_id;

    // 1.20.1 and older have no configuration phase: the server enters play as
    // soon as it has sent the profile, and the registries ride in the game
    // login packet rather than in registry_data packets.
    let no_config = conn
        .translation
        .as_deref()
        .is_some_and(|t| t.no_config_phase());
    if !no_config {
        send_login(&mut conn, ServerboundLogin::LoginAcknowledged).await?;
    }
    if let Some(threshold) = login.outbound_threshold {
        conn.set_outbound_compression(threshold);
    }
    send_ordered(&event_tx, NetworkEvent::LoggedIn);

    let joined = if no_config {
        tracing::info!("Skipping configuration phase");
        read_inline_registries(&mut conn).await?
    } else {
        tracing::info!("Entering configuration phase");
        Joined {
            configured: config_sequence(
                &mut conn,
                view_distance,
                chat_options,
                skin_options,
                &event_tx,
                &mut game_packet_rx,
                None,
            )
            .await?,
            deferred_login: None,
        }
    };

    tracing::info!("Entering game state");
    let (key_pair_tx, key_pair_rx) = mpsc::unbounded_channel();
    let biome_colors = extract_biome_climate(&joined.configured.registries);
    publish_enchantment_names(&joined.configured.registries); // Eternal: CIT
    send_ordered(
        &event_tx,
        NetworkEvent::BiomeColors {
            colors: biome_colors,
        },
    );
    send_ordered(&event_tx, NetworkEvent::Connected);

    game_loop(
        conn,
        &event_tx,
        GameLoopArgs {
            block_state_table: BlockStateTable::for_protocol(wire),
            outbound_tx: game_packet_tx,
            outbound_rx: game_packet_rx,
            joined,
            view_distance,
            chat_options,
            skin_options,
            chat: ChatSender::new(profile_id, uuid, access_token, key_pair_tx),
            key_pair_rx,
        },
    )
    .await
}

/// What the phases before the game loop produced.
struct Joined {
    configured: Configured,
    /// The game `login` frame, when it was already read off the wire: a server
    /// with no configuration phase sends it before the game loop starts, which
    /// then replays it as its first packet.
    deferred_login: Option<Box<[u8]>>,
}

/// What a configuration phase leaves the session with.
struct Configured {
    registries: std::sync::Arc<eternal_game::net::registry_holder::RegistryHolder>,
    dialogs: std::sync::Arc<DialogRegistry>,
}

/// Reads the registries a pre-configuration-phase server ships inside its game
/// `login` packet, returning them with the untranslated login frame for the
/// game loop to replay. That frame is the first the server sends after the
/// profile (`PlayerList.placeNewPlayer`), with no acknowledgement in between.
async fn read_inline_registries(conn: &mut Conn) -> Result<Joined, ConnectionError> {
    let login = conn.reader.read().await?;
    super::capture::record(Phase::Game, &login);
    let translation = conn
        .translation
        .as_deref()
        .expect("translation for a config-less version");
    let Some(frames) = translation.split_login_registries(&login) else {
        // A server that turns the join away here does it with a play-phase
        // disconnect, the login phase having already ended.
        if let Some(raw) = translation.translate_game_frame(login)
            && let Some(reason) = super::lifecycle_wire::read_disconnect(&raw)
        {
            return Err(ConnectionError::Disconnected(reason));
        }
        return Err(ConnectionError::Disconnected(
            "could not read the registries from the login packet".into(),
        ));
    };

    let mut registries = Registries::default();
    for frame in frames {
        if let Some(ConfigFrame::Config(ConfigPacket::RegistryData(data))) =
            super::config_wire::read_or_skip(&frame)
        {
            registries
                .append_or_skip(eternal_core::version::session_protocol(), data)
                .map_err(ConnectionError::Disconnected)?;
        }
    }
    Ok(Joined {
        configured: Configured {
            registries: std::sync::Arc::new(registries.holder),
            dialogs: Default::default(),
        },
        deferred_login: Some(login),
    })
}

/// Adopts the server's protocol as the wire version when translation data
/// for it exists, so one client joins any supported server version;
/// otherwise the launched version is kept (and the server shows its own
/// mismatch message, as before). A launched version without translation
/// data (listed for pings, not yet joinable) can never complete a join —
/// the handshake either gets the server's mismatch rejection or succeeds
/// and breaks mid-connect on untranslated packets — so it is refused up
/// front on every path, a failed probe or a stale server-list `known`
/// protocol included. The protocol comes from `known` (a server-list ping)
/// or a status probe. Sets the session protocol and the matching
/// block-state table, so it must run before the login handshake and before
/// any world state loads.
async fn negotiate_wire_version(
    server_addr: &ServerAddr,
    known: Option<i32>,
) -> Result<i32, ConnectionError> {
    let selected = eternal_core::version::selected_protocol();
    let probed = match known {
        Some(p) => Some(p),
        None => {
            let probe = async {
                let (status, _) = super::resolve::request_status(server_addr).await.ok()?;
                Some(status.version?.protocol)
            };
            let probed = tokio::time::timeout(std::time::Duration::from_secs(5), probe)
                .await
                .ok()
                .flatten();
            if let Some(probed) = probed {
                remember_protocol(server_addr, probed);
            }
            probed
        }
    };
    let wire = resolve_wire(probed, selected).map_err(|p| {
        let name = pomme_protocol::ProtocolVersion::from_protocol(p)
            .map(|v| v.name.to_string())
            .unwrap_or_else(|| format!("protocol {p}"));
        ConnectionError::Unjoinable(name)
    })?;
    tracing::info!("Negotiated wire protocol {wire}");
    adopt_wire_protocol(wire);
    Ok(wire)
}

/// Eternal: each server's protocol from its last probe this run, so joining
/// it again (or a direct connect after a disconnect) skips the probe.
static PROBED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, i32>>> =
    std::sync::LazyLock::new(Default::default);

fn protocol_key(server: &ServerAddr) -> String {
    format!("{}:{}", server.host.to_ascii_lowercase(), server.port)
}

fn remembered_protocol(server: &ServerAddr) -> Option<i32> {
    PROBED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&protocol_key(server))
        .copied()
}

fn remember_protocol(server: &ServerAddr, protocol: i32) {
    PROBED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(protocol_key(server), protocol);
}

/// Publish the adopted wire identity before either transport starts login.
fn select_block_protocol(event_tx: &Sender<NetworkEvent>, protocol: i32) {
    // Builds the table here, so the game thread only switches to it.
    let _ = eternal_world::block::BlockStateTable::for_protocol(protocol);
    send_ordered(event_tx, NetworkEvent::ProtocolSelected { protocol });
}

/// Speaks `wire` for the rest of the session through the translation layer.
/// Block metadata is selected separately with the same negotiated protocol.
fn adopt_wire_protocol(wire: i32) {
    eternal_core::version::set_session_protocol(wire);
}

/// The wire protocol to speak given the probed server protocol and the
/// launched (`selected`) one; `Err` carries an unjoinable outcome (see
/// [`negotiate_wire_version`]). Inert while `selected` is joinable — every
/// arm then yields a joinable wire.
fn resolve_wire(probed: Option<i32>, selected: i32) -> Result<i32, i32> {
    let wire = match probed {
        Some(p) if super::translate::joinable(p) => p,
        Some(p) => {
            tracing::warn!("Server speaks unsupported protocol {p}; falling back to {selected}");
            selected
        }
        None => {
            tracing::warn!("Server protocol probe failed; falling back to {selected}");
            selected
        }
    };
    if super::translate::joinable(wire) {
        Ok(wire)
    } else {
        Err(wire)
    }
}

/// Returns the game profile id the server logged us in as.
async fn login_sequence(
    conn: &mut Conn,
    uuid: &uuid::Uuid,
    access_token: Option<&str>,
) -> Result<uuid::Uuid, ConnectionError> {
    loop {
        // Older-version layouts are rewritten before the decode (26.1's
        // login_finished lacks the trailing session id).
        let raw = conn.reader.read().await?;
        super::capture::record(Phase::Login, &raw);
        let raw = match conn.translation.as_deref() {
            Some(t) => t.translate_login_frame(raw),
            None => raw,
        };
        let packet = login::read_frame(&raw)?;
        tracing::info!("Login packet: {:?}", std::mem::discriminant(&packet));
        match packet {
            LoginPacket::Hello(hello) => {
                handle_encryption(conn, &hello, uuid, access_token).await?;
            }
            LoginPacket::Compression(threshold) => {
                conn.set_compression_threshold(threshold);
                tracing::info!("Compression enabled (threshold: {threshold})");
            }
            other => {
                if let Some(id) = shared_login_packet(conn, other).await? {
                    return Ok(id);
                }
            }
        }
    }
}

/// The login packets every version handles alike; `Some` is the profile id
/// once `login_finished` arrives.
async fn shared_login_packet(
    conn: &mut Conn,
    packet: LoginPacket,
) -> Result<Option<uuid::Uuid>, ConnectionError> {
    match packet {
        LoginPacket::Finished(finished) => {
            let id = uuid::Uuid::from_u128(finished.profile.id);
            tracing::info!("Login success: {} ({id})", finished.profile.name);
            return Ok(Some(id));
        }
        LoginPacket::Hello(_) | LoginPacket::Compression(_) => {
            return Err(ConnectionError::Encryption(
                "the server mixed login handshakes of different versions".into(),
            ));
        }
        LoginPacket::Disconnect(reason) => {
            let reason = eternal_text::text::component_from_json(&reason).plain_text();
            return Err(ConnectionError::Disconnected(
                eternal_text::text::strip_formatting(&reason),
            ));
        }
        // Vanilla `handleRequestCookie`: from what an earlier transfer
        // carried over.
        LoginPacket::CookieRequest(key) => {
            let payload = conn.cookies.get(&key);
            send_login(conn, ServerboundLogin::CookieResponse { key, payload }).await?;
        }
        // Vanilla `handleCustomQuery`: every query is answered as not
        // understood, which a server waiting on one needs to carry on.
        LoginPacket::CustomQuery { transaction_id } => {
            send_login(conn, ServerboundLogin::CustomQueryAnswer { transaction_id }).await?;
        }
    }
    Ok(None)
}

/// The protocol whose login [`login_sequence_778`] speaks.
const LOGIN_778: i32 = 778;
/// 26.4's clientbound login ids that differ from the native table's
/// (`protocol-26.4.json`): `key` and `setup_compression` took `hello`'s and
/// `login_compression`'s slots, and `apply_options` was appended. The rest
/// keep their native ids and layouts, but for `login_finished`'s trailing
/// options byte.
const KEY_778: u32 = 1;
const FINISHED_778: u32 = 2;
const SETUP_COMPRESSION_778: u32 = 3;
const APPLY_OPTIONS_778: u32 = 6;
/// Serverbound: `key` keeps its id, `options_applied` was appended.
const SERVERBOUND_KEY_778: u32 = 1;
const OPTIONS_APPLIED_778: u32 = 5;
/// `ConnectionOptionsPacket.Flags`.
const OPTION_ENCRYPTION: u8 = 0x01;
const OPTION_COMPRESSION: u8 = 0x02;

/// What login leaves the connection with.
struct LoginOutcome {
    profile_id: uuid::Uuid,
    /// 26.4 compresses outbound only once `login_acknowledged` has gone out
    /// uncompressed.
    outbound_threshold: Option<i32>,
}

/// 26.4's login, as `ClientHandshakePacketListenerImpl` runs it:
/// - `key` carries the server's X25519 key; the client joins the session server
///   with the exchange's hash, then answers with its own key and the integrity
///   digest (`session_keys`), still in plaintext
/// - `apply_options` turns encryption on: inbound at once, outbound after the
///   client's `options_applied`
/// - `setup_compression` only stores the threshold; `login_finished`'s options
///   turn compression on, inbound at once and outbound after
///   `login_acknowledged`
async fn login_sequence_778(
    conn: &mut Conn,
    username: &str,
    uuid: &uuid::Uuid,
    access_token: Option<&str>,
) -> Result<LoginOutcome, ConnectionError> {
    let mut keys = None;
    let mut threshold = -1;
    loop {
        let raw = conn.reader.read().await?;
        super::capture::record(Phase::Login, &raw);
        let mut r = pomme_protocol::codec::Reader::new(&raw);
        match r.varint()? {
            KEY_778 => {
                let salt = r.i64()?;
                let server_id = r.utf(20)?.to_owned();
                let server_key = r.byte_array(384)?.to_vec();
                let should_authenticate = r.bool()?;
                let exchange =
                    super::session_keys::key_exchange(&super::session_keys::KeyExchangeParams {
                        username,
                        protocol: LOGIN_778,
                        salt,
                        should_authenticate,
                        server_id: &server_id,
                        server_key: &server_key,
                    })
                    .map_err(ConnectionError::Encryption)?;
                if should_authenticate {
                    authenticate(access_token, uuid, &exchange.server_hash).await?;
                }
                let mut frame = Vec::with_capacity(2 + exchange.client_key.len() + 32);
                pomme_protocol::wire::write_varint(&mut frame, SERVERBOUND_KEY_778);
                pomme_protocol::wire::write_varint(&mut frame, exchange.client_key.len() as u32);
                frame.extend_from_slice(&exchange.client_key);
                frame.extend_from_slice(&exchange.signature);
                conn.writer.write(&frame).await?;
                keys = Some(exchange.stream_keys);
            }
            APPLY_OPTIONS_778 => {
                let options = r.u8()?;
                if options & OPTION_ENCRYPTION != 0 {
                    let keys = keys.as_ref().ok_or_else(|| {
                        ConnectionError::Encryption("encryption asked for before a key".into())
                    })?;
                    conn.set_inbound_stream(keys);
                    let mut ack = Vec::with_capacity(1);
                    pomme_protocol::wire::write_varint(&mut ack, OPTIONS_APPLIED_778);
                    conn.writer.write(&ack).await?;
                    conn.set_outbound_stream(keys);
                    tracing::info!("Encryption enabled");
                } else {
                    let mut ack = Vec::with_capacity(1);
                    pomme_protocol::wire::write_varint(&mut ack, OPTIONS_APPLIED_778);
                    conn.writer.write(&ack).await?;
                }
                if options & OPTION_COMPRESSION != 0 {
                    conn.set_compression_threshold(threshold);
                }
            }
            SETUP_COMPRESSION_778 => threshold = r.var_i32()?,
            FINISHED_778 => {
                let (&options, frame) = raw
                    .split_last()
                    .ok_or_else(|| r.error("login_finished options"))?;
                let packet = login::read_frame(frame)?;
                let compress = options & OPTION_COMPRESSION != 0 && threshold >= 0;
                if compress {
                    conn.set_inbound_compression(threshold);
                    tracing::info!("Compression enabled (threshold: {threshold})");
                }
                if let Some(profile_id) = shared_login_packet(conn, packet).await? {
                    return Ok(LoginOutcome {
                        profile_id,
                        outbound_threshold: compress.then_some(threshold),
                    });
                }
            }
            _ => {
                let packet = login::read_frame(&raw)?;
                shared_login_packet(conn, packet).await?;
            }
        }
    }
}

/// Joins the session server as `uuid` with `server_hash`, which the server
/// then checks with `hasJoined`.
async fn authenticate(
    access_token: Option<&str>,
    uuid: &uuid::Uuid,
    server_hash: &str,
) -> Result<(), ConnectionError> {
    let access_token = access_token.ok_or_else(|| {
        ConnectionError::Auth("server requires authentication but no access token provided".into())
    })?;
    tracing::info!("Authenticating with session server (uuid: {uuid})");
    super::session::join(access_token, uuid, server_hash)
        .await
        .map_err(ConnectionError::Auth)?;
    tracing::info!("Session server authentication successful");
    Ok(())
}

async fn send_login(conn: &mut Conn, packet: ServerboundLogin) -> std::io::Result<()> {
    conn.writer.write(&packet.encode()).await
}

async fn handle_encryption(
    conn: &mut Conn,
    hello: &login::Hello,
    uuid: &uuid::Uuid,
    access_token: Option<&str>,
) -> Result<(), ConnectionError> {
    let e = super::crypt::key_exchange(&hello.public_key, &hello.challenge)
        .map_err(ConnectionError::Encryption)?;

    if hello.should_authenticate {
        let hash = super::session::server_hash(&hello.server_id, &e.secret_key, &hello.public_key);
        authenticate(access_token, uuid, &hash).await?;
    } else {
        tracing::info!("Server does not require authentication");
    }

    let key = ServerboundLogin::Key {
        key: e.encrypted_secret_key,
        encrypted_challenge: e.encrypted_challenge,
    };
    send_login(conn, key).await?;

    conn.set_encryption_key(e.secret_key);
    tracing::info!("Encryption enabled");
    Ok(())
}

async fn config_sequence(
    conn: &mut Conn,
    view_distance: u8,
    chat_options: eternal_game::client_options::ChatOptions,
    skin_options: eternal_game::client_options::SkinOptions,
    event_tx: &Sender<NetworkEvent>,
    outbound_rx: &mut mpsc::UnboundedReceiver<Outbound>,
    // `Some` on a mid-session reconfiguration: the previous registries,
    // kept when the server re-sends nothing (vanilla's RegistryDataCollector
    // returns the original registries unchanged in that case).
    previous: Option<&Configured>,
) -> Result<Configured, ConnectionError> {
    let protocol = eternal_core::version::session_protocol();
    let mut registries = Registries::default();
    let mut received_dialog_tags = None;
    let mut received_timeline_tags = None;

    // Vanilla sends brand and client information once, from the login
    // listener; a reconfiguration sends neither.
    if previous.is_none() {
        // Some servers key off the brand.
        let brand = GamePacket::CustomPayload {
            id: "minecraft:brand".into(),
            data: super::brand_payload(),
        };
        write_config_packet(conn, &brand).await?;
        let information = super::client_information(view_distance, chat_options, skin_options);
        write_config_packet(conn, &GamePacket::ClientInformation(information)).await?;
    }

    // Older wire versions translate each frame first (765's registry_data
    // fans out into several, hence the queue).
    let mut pending = std::collections::VecDeque::new();
    // Eternal: unknown ids in a row; see `config_wire::is_unknown_id`.
    let mut unknown_run = 0u32;
    loop {
        let packet = if let Some(packet) = pending.pop_front() {
            packet
        } else {
            tokio::select! {
                raw = conn.reader.read() => {
                    let raw = raw?;
                    super::capture::record(Phase::Configuration, &raw);
                    let frames = match conn.translation.as_deref() {
                        Some(t) => t.translate_config_frame(raw),
                        None => vec![raw],
                    };
                    for frame in frames {
                        if super::dialog::handle_raw_dialog_packet(
                            Phase::Configuration,
                            &frame,
                            event_tx,
                        ) {
                            continue;
                        }
                        // Eternal: the server went on in play while the client
                        // waits in configuration; vanilla disconnects on the
                        // first such frame, so don't hang behind a stream of them.
                        if super::config_wire::is_unknown_id(&frame) {
                            unknown_run += 1;
                            if unknown_run == 1 {
                                tracing::warn!(
                                    len = frame.len(),
                                    "Configuration frame with an unknown id: {:02x?}",
                                    &frame[..frame.len().min(8)]
                                );
                            }
                            if unknown_run >= 16 {
                                return Err(ConnectionError::Disconnected(
                                    "Network Protocol Error: the server kept sending \
                                     packets the configuration phase doesn't have"
                                        .into(),
                                ));
                            }
                            continue;
                        }
                        unknown_run = 0;
                        pending.extend(super::config_wire::read_or_skip(&frame));
                    }
                    continue;
                }
                // `Some(..)` disables the branch when the channel closes instead
                // of busy-looping on a closed receiver.
                Some(outbound) = outbound_rx.recv() => {
                    if let Outbound::CustomClick { id, payload } = &outbound {
                        if let Some(frame) =
                            custom_click_frame(Phase::Configuration, id, payload.as_ref())
                        {
                            write_config_frame(conn, frame).await?;
                        }
                    } else if let Outbound::Packet(packet) = outbound
                        && matches!(
                            *packet,
                            GamePacket::ResourcePack { .. } | GamePacket::AcceptCodeOfConduct
                        )
                    {
                        write_config_packet(conn, &packet).await?;
                    }
                    // Anything else is discarded: vanilla defers its outbound
                    // queue, but pomme's game keeps ticking through a
                    // reconfiguration, so stale movement/actions are best dropped.
                    continue;
                }
            }
        };
        match packet {
            ConfigFrame::Config(ConfigPacket::RegistryData(data)) => registries
                .append_or_skip(protocol, data)
                .map_err(ConnectionError::Disconnected)?,
            ConfigFrame::Tags(tags) => {
                // A later packet replaces an earlier one's tags per registry.
                if let Some(tags) = registry_tags(&tags, DIALOG_REGISTRY) {
                    received_dialog_tags = Some(tags);
                }
                if let Some(tags) = registry_tags(&tags, super::environment_wire::TIMELINE_REGISTRY)
                {
                    received_timeline_tags = Some(tags);
                }
                forward_tags(event_tx, &tags);
            }
            ConfigFrame::Config(ConfigPacket::EnabledFeatures(features)) => send_ordered(
                event_tx,
                NetworkEvent::EnabledFeatures {
                    minecart_improvements: features
                        .iter()
                        .any(|feature| feature == MINECART_IMPROVEMENTS_FEATURE),
                },
            ),
            ConfigFrame::Config(ConfigPacket::SelectKnownPacks(offered)) => {
                let known = registries.select_packs(protocol, &offered);
                write_config_frame(conn, ServerboundConfig::SelectKnownPacks(known).encode())
                    .await?;
            }
            // Eternal: the prompt is the app's; its answer comes back as an
            // `accept_code_of_conduct` (or a disconnect).
            ConfigFrame::Config(ConfigPacket::CodeOfConduct(text)) => {
                send_ordered(event_tx, NetworkEvent::CodeOfConduct { text });
            }
            ConfigFrame::Lifecycle(LifecyclePacket::KeepAlive(id)) => {
                write_config_packet(conn, &GamePacket::KeepAlive { id }).await?;
            }
            ConfigFrame::Lifecycle(LifecyclePacket::Ping(id)) => {
                write_config_packet(conn, &GamePacket::Pong { id }).await?;
            }
            ConfigFrame::Config(ConfigPacket::FinishConfiguration) => {
                write_config_frame(conn, ServerboundConfig::FinishConfiguration.encode()).await?;
                return Ok(match previous {
                    Some(previous) if !registries.received => Configured {
                        registries: previous.registries.clone(),
                        dialogs: match received_dialog_tags {
                            Some(tags) => std::sync::Arc::new(previous.dialogs.with_tags(tags)),
                            None => previous.dialogs.clone(),
                        },
                    },
                    // TODO: timeline tags resent without registry data
                    // keep the previous resolution.
                    _ => {
                        super::environment_wire::resolve_timeline_tags(
                            &mut registries.holder,
                            &received_timeline_tags.unwrap_or_default(),
                        );
                        Configured {
                            dialogs: std::sync::Arc::new(dialog_registry(
                                &registries.holder,
                                received_dialog_tags.unwrap_or_default(),
                            )),
                            registries: std::sync::Arc::new(registries.holder),
                        }
                    }
                });
            }
            ConfigFrame::Lifecycle(LifecyclePacket::Disconnect(reason)) => {
                return Err(ConnectionError::Disconnected(
                    super::lifecycle_wire::disconnect_reason(&reason),
                ));
            }
            ConfigFrame::Config(ConfigPacket::CookieRequest(key)) => {
                let payload = conn.cookies.get(&key);
                let response = ServerboundConfig::CookieResponse { key, payload };
                write_config_frame(conn, response.encode()).await?;
            }
            ConfigFrame::Cookie(super::cookies::CookiePacket::Store { key, payload }) => {
                conn.cookies.store(key, payload);
            }
            ConfigFrame::Cookie(super::cookies::CookiePacket::Transfer {
                host,
                port,
                properties,
            }) => {
                super::resolve::set_transfer_properties(&host, port, properties);
                return Err(ConnectionError::Transfer { host, port });
            }
            ConfigFrame::Cookie(super::cookies::CookiePacket::Request(_)) => {}
            ConfigFrame::ResourcePack(packet) => {
                super::resource_pack_wire::handle_resource_pack_packet(packet, event_tx);
            }
            // The other lifecycle packets belong to the game phase.
            ConfigFrame::Lifecycle(_) => {}
        }
    }
}

/// Eternal: the synced enchantment names by protocol id, for custom item
/// texture rules that name enchantments.
fn publish_enchantment_names(holder: &eternal_game::net::registry_holder::RegistryHolder) {
    let id = pomme_registry::identifier::Identifier::new(crate::net::ENCHANTMENT_REGISTRY);
    if let Some(registry) = holder.get(&id) {
        eternal_game::world::block::cit::set_enchantment_names(
            registry.map.keys().map(ToString::to_string).collect(),
        );
    }
}

/// The synced biome registry, in protocol-id order.
pub fn biome_registry(
    holder: &eternal_game::net::registry_holder::RegistryHolder,
) -> Option<&eternal_game::net::registry_holder::Registry> {
    holder.get(&pomme_registry::identifier::Identifier::new(
        "minecraft:worldgen/biome",
    ))
}

/// How many biomes chunk sections can name.
pub fn biome_count(holder: &eternal_game::net::registry_holder::RegistryHolder) -> usize {
    biome_registry(holder).map_or(0, |registry| registry.map.len())
}

fn extract_biome_climate(
    holder: &eternal_game::net::registry_holder::RegistryHolder,
) -> std::collections::HashMap<u32, eternal_render::renderer::chunk::mesher::BiomeClimate> {
    use eternal_render::renderer::chunk::mesher::{BiomeClimate, GrassColorModifier, int_to_rgb};

    let mut result = std::collections::HashMap::new();
    if let Some(registry) = biome_registry(holder) {
        // Eternal: connected-texture rules limited by `biomes=` read these.
        eternal_render::renderer::chunk::ctm::overlay::set_biome_names(
            registry.map.keys().map(ToString::to_string),
        );
        for (id, (_, nbt)) in registry.map.iter().enumerate() {
            let temp = nbt_float(nbt, "temperature").unwrap_or(0.8);
            let downfall = nbt_float(nbt, "downfall").unwrap_or(0.4);

            let effects = nbt.get("effects").and_then(|v| match v {
                simdnbt::owned::NbtTag::Compound(c) => Some(c),
                _ => None,
            });

            let grass_color_override = effects
                .and_then(|e| nbt_color_from_compound(e, "grass_color"))
                .map(int_to_rgb);

            let foliage_color_override = effects
                .and_then(|e| nbt_color_from_compound(e, "foliage_color"))
                .map(int_to_rgb);

            let dry_foliage_color_override = effects
                .and_then(|e| nbt_color_from_compound(e, "dry_foliage_color"))
                .map(int_to_rgb);

            let water_color = effects
                .and_then(|e| nbt_color_from_compound(e, "water_color"))
                .map(int_to_rgb)
                .unwrap_or_else(|| int_to_rgb(0x3F76E4));

            let grass_color_modifier = effects
                .and_then(|e| nbt_string_from_compound(e, "grass_color_modifier"))
                .map(|s| match s.as_str() {
                    "dark_forest" => GrassColorModifier::DarkForest,
                    "swamp" => GrassColorModifier::Swamp,
                    _ => GrassColorModifier::None,
                })
                .unwrap_or(GrassColorModifier::None);

            result.insert(
                id as u32,
                BiomeClimate {
                    temperature: temp,
                    downfall,
                    grass_color_override,
                    grass_color_modifier,
                    foliage_color_override,
                    dry_foliage_color_override,
                    water_color,
                },
            );
        }
    }
    tracing::info!("Extracted {} biome climate entries", result.len());
    result
}

fn nbt_float(nbt: &simdnbt::owned::NbtCompound, key: &str) -> Option<f32> {
    nbt.get(key).and_then(|v| match v {
        simdnbt::owned::NbtTag::Float(f) => Some(*f),
        simdnbt::owned::NbtTag::Double(d) => Some(*d as f32),
        _ => None,
    })
}

fn nbt_color_from_compound(compound: &simdnbt::owned::NbtCompound, key: &str) -> Option<i32> {
    compound.get(key).and_then(|v| match v {
        simdnbt::owned::NbtTag::Int(i) => Some(*i),
        simdnbt::owned::NbtTag::Long(l) => Some(*l as i32),
        simdnbt::owned::NbtTag::String(s) => {
            let s = s.to_string();
            let hex = s.strip_prefix('#').unwrap_or(&s);
            i32::from_str_radix(hex, 16).ok()
        }
        _ => None,
    })
}

pub fn chat_types_from_registry_holder(
    holder: &eternal_game::net::registry_holder::RegistryHolder,
) -> super::chat::ChatTypeRegistry {
    let key: pomme_registry::identifier::Identifier = "minecraft:chat_type".into();
    let entries = holder
        .get(&key)
        .map(|registry| registry.map.values().cloned().collect())
        .unwrap_or_default();
    super::chat::ChatTypeRegistry::from_entries(entries)
}

/// The registry the dialog glyphs and holders resolve against.
const DIALOG_REGISTRY: &str = "minecraft:dialog";
/// `FeatureFlags.MINECART_IMPROVEMENTS`, which `useExperimentalMovement` reads.
const MINECART_IMPROVEMENTS_FEATURE: &str = "minecraft:minecart_improvements";

fn dialog_registry_key() -> pomme_registry::identifier::Identifier {
    DIALOG_REGISTRY.into()
}

fn dialog_registry(
    holder: &eternal_game::net::registry_holder::RegistryHolder,
    tags: std::collections::HashMap<String, Vec<usize>>,
) -> DialogRegistry {
    let entries = holder
        .get(&dialog_registry_key())
        .map(|registry| {
            registry
                .map
                .iter()
                .map(|(id, nbt)| (id.to_string(), nbt.clone()))
                .collect()
        })
        .unwrap_or_default();
    DialogRegistry::new(entries, tags)
}

/// One registry's tags from an `update_tags` packet, if it has any.
fn registry_tags(
    tags: &Tags,
    registry: &str,
) -> Option<std::collections::HashMap<String, Vec<usize>>> {
    Some(
        tags.get(registry)?
            .iter()
            .map(|(name, elements)| {
                let entries = elements
                    .iter()
                    .filter_map(|&id| usize::try_from(id).ok())
                    .collect();
                (name.clone(), entries)
            })
            .collect(),
    )
}

/// Forwards the item and `minecraft:block` tags of an `update_tags` packet,
/// and the placeable paintings.
fn forward_tags(event_tx: &Sender<NetworkEvent>, tags: &Tags) {
    send_ordered(
        event_tx,
        NetworkEvent::ItemTags(super::recipe_wire::item_tags(tags)),
    );
    if let Some(paintings) = tags.get(super::PAINTING_VARIANT_REGISTRY) {
        let placeable = paintings
            .iter()
            .find(|(name, _)| name.as_str() == "minecraft:placeable")
            .map(|(_, elements)| elements.clone())
            .unwrap_or_default();
        send_ordered(event_tx, NetworkEvent::PlaceablePaintings(placeable));
    }
    // Eternal: `DamageTypeTags.NO_HURT_SOUND`.
    let no_hurt = tags
        .get("minecraft:damage_type")
        .and_then(|t| {
            t.iter()
                .find(|(n, _)| n.as_str() == "minecraft:no_hurt_sound")
        })
        .map(|(_, e)| e.clone())
        .unwrap_or_default();
    send_ordered(event_tx, NetworkEvent::NoHurtSoundDamage(no_hurt));
    let Some(tags) = tags.get("minecraft:block") else {
        return;
    };
    let tags = tags
        .iter()
        .map(|(name, elements)| (name.clone(), elements.clone()))
        .collect();
    send_ordered(event_tx, NetworkEvent::BlockTags { tags });
}

fn nbt_string_from_compound(compound: &simdnbt::owned::NbtCompound, key: &str) -> Option<String> {
    compound.get(key).and_then(|v| match v {
        simdnbt::owned::NbtTag::String(s) => Some(s.to_string()),
        _ => None,
    })
}

struct GameLoopArgs {
    block_state_table: BlockStateTable,
    outbound_tx: mpsc::UnboundedSender<Outbound>,
    outbound_rx: mpsc::UnboundedReceiver<Outbound>,
    joined: Joined,
    view_distance: u8,
    chat_options: eternal_game::client_options::ChatOptions,
    skin_options: eternal_game::client_options::SkinOptions,
    chat: ChatSender,
    key_pair_rx: mpsc::UnboundedReceiver<Option<std::sync::Arc<ProfileKeyPair>>>,
}

async fn game_loop(
    mut conn: Conn,
    event_tx: &Sender<NetworkEvent>,
    args: GameLoopArgs,
) -> Result<(), ConnectionError> {
    let GameLoopArgs {
        block_state_table,
        outbound_tx,
        mut outbound_rx,
        joined,
        view_distance,
        chat_options,
        skin_options,
        mut chat,
        mut key_pair_rx,
    } = args;
    let Joined {
        mut configured,
        mut deferred_login,
    } = joined;
    let mut chat_types = chat_types_from_registry_holder(&configured.registries);
    let sender = PacketSender::new(outbound_tx);
    let mut batch_size_calculator = super::chunk_batch::ChunkBatchSizeCalculator::default();
    let shared_tree: eternal_net::commands::SharedCommandTree =
        std::sync::Arc::new(parking_lot::Mutex::new(None));

    // Share the registries with the game loop for hashing predicted container
    // clicks.
    send_ordered(
        event_tx,
        NetworkEvent::Registries(configured.registries.clone()),
    );
    send_ordered(
        event_tx,
        NetworkEvent::DialogRegistry(configured.dialogs.clone()),
    );

    let translation_session = conn.translation.clone();
    let translation = translation_session.as_deref();
    let mut inbound_chat =
        super::chat::InboundChat::for_protocol(eternal_core::version::session_protocol());
    let mut chat_tick = tokio::time::interval(std::time::Duration::from_millis(50));
    chat_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    if deferred_login.is_some() {
        // 1.20.1 sends both from its login handler, where later versions send
        // them in the configuration phase (ClientPacketListener.handleLogin).
        let info = GamePacket::ClientInformation(super::client_information(
            view_distance,
            chat_options,
            skin_options,
        ));
        write_game_frame(&mut conn.writer, translation, info.encode()).await?;

        let brand = GamePacket::CustomPayload {
            id: "minecraft:brand".into(),
            data: super::brand_payload(),
        };
        write_game_frame(&mut conn.writer, translation, brand.encode()).await?;
    }
    // Frames a translation produced ahead of the one it returned (an older
    // explosion's knockback, say), already translated.
    let mut lifted = std::collections::VecDeque::<Box<[u8]>>::new();
    loop {
        let raw = if let Some(frame) = lifted.pop_front() {
            frame
        } else {
            let raw = if let Some(raw) = deferred_login.take() {
                Ok(raw)
            } else {
                // TODO: reads and writes share this task, so a blocked write
                // stops the client reading. Harmless against a socket, but an
                // integrated server on a bounded pipe can deadlock; split the
                // writer out.
                tokio::select! {
                    Some(out) = outbound_rx.recv() => {
                        // Eternal: what the game queued meanwhile goes in the
                        // same write; nothing waits for more.
                        conn.writer
                            .queue_ready(out, &mut outbound_rx, |writer, out| {
                                queue_outbound(writer, out, translation, &mut chat, &shared_tree)
                            })
                            .await?;
                        continue;
                    }
                    Some(key_pair) = key_pair_rx.recv() => {
                        if let Some(frame) = chat.key_pair_ready(key_pair) {
                            write_game_frame(&mut conn.writer, translation, frame).await?;
                        }
                        continue;
                    }
                    _ = chat_tick.tick() => {
                        chat.tick();
                        continue;
                    }
                    raw = conn.reader.read() => raw,
                }
            };
            let raw = raw?;
            super::capture::record(Phase::Game, &raw);
            if let Some(flag) = translation.and_then(|t| t.server_data_secure_chat(&raw)) {
                super::lifecycle_wire::send_secure_chat(flag, event_tx);
            }
            match translation {
                Some(t) => match t.translate_game_frame(raw) {
                    Some(raw) => {
                        let before = t.take_before();
                        if before.is_empty() {
                            raw
                        } else {
                            lifted.extend(before);
                            lifted.push_back(raw);
                            lifted.pop_front().unwrap()
                        }
                    }
                    None => continue,
                },
                None => raw,
            }
        };
        match super::chat::handle_raw_chat_packet(&raw, event_tx, &chat_types, &mut inbound_chat) {
            Some(Err(ChatPacketError::Malformed(error))) => {
                tracing::warn!("Skipping malformed chat packet: {error}");
                continue;
            }
            Some(Err(ChatPacketError::Disconnect(key))) => {
                return Err(ConnectionError::ClientDisconnect(key));
            }
            Some(Ok(())) => continue,
            None => {}
        }
        match super::cookies::read_game_frame(&raw) {
            Some(Ok(super::cookies::CookiePacket::Store { key, payload })) => {
                conn.cookies.store(key, payload);
                continue;
            }
            Some(Ok(super::cookies::CookiePacket::Request(key))) => {
                let payload = conn.cookies.get(&key);
                if let Some(frame) =
                    super::cookies::response_frame(Phase::Game, &key, payload.as_deref())
                {
                    write_game_frame(&mut conn.writer, translation, frame).await?;
                }
                continue;
            }
            Some(Ok(super::cookies::CookiePacket::Transfer {
                host,
                port,
                properties,
            })) => {
                super::resolve::set_transfer_properties(&host, port, properties);
                return Err(ConnectionError::Transfer { host, port });
            }
            Some(Err(e)) => {
                tracing::warn!("Skipping malformed cookie or transfer packet: {e}");
                continue;
            }
            None => {}
        }
        if let Some(login) = super::lifecycle_wire::read_login(&raw) {
            match login {
                Ok(mut login) => {
                    inbound_chat.reset();
                    if eternal_core::version::session_protocol() < 776 {
                        login.online_mode = conn.is_encrypted();
                    }
                    super::lifecycle_wire::login_events(&login, &configured.registries, event_tx);
                }
                Err(e) => tracing::warn!("Skipping malformed login packet: {e}"),
            }
            continue;
        }
        if super::dialog::handle_raw_dialog_packet(Phase::Game, &raw, event_tx)
            || handle_raw_game_packet(
                &raw,
                block_state_table,
                &configured.registries,
                &sender,
                &shared_tree,
                &mut batch_size_calculator,
                event_tx,
            )
        {
            continue;
        }
        match super::read_raw_frame(&raw, START_CONFIGURATION) {
            Some(Ok(())) => {
                // Eternal: logged on the net thread, in order with the frames
                // around it, to tell a real reconfiguration from a stray one.
                tracing::info!("start_configuration received ({} bytes)", raw.len());
                // Vanilla clears the client level before acknowledging
                // (ClientPacketListener.handleConfigurationStart); chat
                // survives the transition, block tags don't. Whatever the
                // game queued goes first, then the pending chat
                // acknowledgement.
                // TODO: chat events still in flight to the game thread
                // miss this ack; the next login resets the tracker anyway.
                send_ordered(event_tx, NetworkEvent::Reconfiguring);
                // Queued, and sent with the acknowledgement below.
                while let Ok(out) = outbound_rx.try_recv() {
                    queue_outbound(&mut conn.writer, out, translation, &mut chat, &shared_tree)?;
                }
                if let Some(frame) = chat.flush_ack() {
                    write_game_frame(&mut conn.writer, translation, frame).await?;
                }
                let ack = GamePacket::ConfigurationAcknowledged.encode();
                write_game_frame(&mut conn.writer, translation, ack).await?;
                // Eternal: the next server announces its own channels.
                crate::voice::forget_announced();
                let next = config_sequence(
                    &mut conn,
                    view_distance,
                    chat_options,
                    skin_options,
                    event_tx,
                    &mut outbound_rx,
                    Some(&configured),
                )
                .await?;
                if !std::sync::Arc::ptr_eq(&next.registries, &configured.registries) {
                    chat_types = chat_types_from_registry_holder(&next.registries);
                    publish_enchantment_names(&next.registries); // Eternal: CIT
                    send_ordered(event_tx, NetworkEvent::Registries(next.registries.clone()));
                    send_ordered(
                        event_tx,
                        NetworkEvent::BiomeColors {
                            colors: extract_biome_climate(&next.registries),
                        },
                    );
                }
                if !std::sync::Arc::ptr_eq(&next.dialogs, &configured.dialogs) {
                    send_ordered(event_tx, NetworkEvent::DialogRegistry(next.dialogs.clone()));
                }
                configured = next;
                // Eternal: back in play, maybe on another server behind a
                // proxy: voice chat asks that server for its secret again.
                crate::voice::on_reconfigure();
                continue;
            }
            Some(Err(e)) => {
                tracing::warn!("Skipping malformed start_configuration packet: {e}");
                continue;
            }
            None => {}
        }
        if let Some(tags) = super::read_raw_frame(&raw, pomme_protocol::tags::read) {
            match tags {
                Ok(tags) => {
                    if let Some(tags) = registry_tags(&tags, DIALOG_REGISTRY) {
                        configured.dialogs =
                            std::sync::Arc::new(configured.dialogs.with_tags(tags));
                        send_ordered(
                            event_tx,
                            NetworkEvent::DialogRegistry(configured.dialogs.clone()),
                        );
                    }
                    forward_tags(event_tx, &tags);
                }
                Err(e) => tracing::warn!("Skipping malformed update_tags packet: {e}"),
            }
        }
    }
}

/// `start_configuration`, which carries nothing.
pub const START_CONFIGURATION: super::RawRead<()> =
    |name, _| (name == "start_configuration").then_some(Ok(()));

/// Eternal: queues, without sending, what one outbound item sends, if
/// anything.
fn queue_outbound(
    writer: &mut RawWriter,
    out: Outbound,
    translation: Option<&super::translate::TranslationSession>,
    chat: &mut ChatSender,
    tree: &eternal_net::commands::SharedCommandTree,
) -> Result<(), ConnectionError> {
    if let Outbound::UseSwing(hand) = out {
        // Already the wire version's frame: the native one has no such packet.
        if let Some(frame) = translation.and_then(|t| t.use_swing_frame(hand)) {
            writer.queue(&frame)?;
        }
        return Ok(());
    }
    if let Some(frame) = outbound_frame(out, translation, chat, tree)? {
        queue_game_frame(writer, translation, frame)?;
    }
    Ok(())
}

/// The native-layout frame one queued outbound item writes, if any.
fn outbound_frame(
    out: Outbound,
    translation: Option<&super::translate::TranslationSession>,
    chat: &mut ChatSender,
    tree: &eternal_net::commands::SharedCommandTree,
) -> Result<Option<Vec<u8>>, ConnectionError> {
    Ok(match out {
        Outbound::Packet(mut packet) => {
            if let Some(t) = translation {
                t.remap_outbound(&mut packet);
            }
            Some(packet.encode())
        }
        Outbound::Raw(bytes) => Some(bytes),
        Outbound::ChatInput(input) => match chat.encode_input(&input, tree.lock().as_deref()) {
            Ok(frame) => Some(frame),
            Err(error) => {
                tracing::warn!("Not sending invalid chat input: {error}");
                None
            }
        },
        Outbound::ChatLogin { online_mode } => {
            chat.login(online_mode);
            None
        }
        Outbound::ChatMark(mark) => chat.mark(*mark),
        Outbound::UseSwing(_) => None,
        Outbound::CustomClick { id, payload } => {
            custom_click_frame(Phase::Game, &id, payload.as_ref())
        }
    })
}

/// A custom click action for `phase`, unless the wire version predates the
/// packet (the id translation passes appended packets through unmapped) or
/// the action doesn't encode.
fn custom_click_frame(
    phase: Phase,
    id: &str,
    payload: Option<&simdnbt::owned::NbtTag>,
) -> Option<Vec<u8>> {
    let wire = PacketTable::for_protocol(eternal_core::version::session_protocol());
    if wire.is_none_or(|t| {
        t.id(phase, Direction::Serverbound, "custom_click_action")
            .is_none()
    }) {
        tracing::debug!("Not sending custom click action {id:?}: the wire version lacks it");
        return None;
    }
    super::chat::encode_outbound_custom_click_action(phase, id, payload)
        .map_err(|e| tracing::warn!("Could not encode custom click action {id:?}: {e}"))
        .ok()
}

/// Writes one native-layout frame, translating it for other wire versions.
async fn write_game_frame(
    writer: &mut RawWriter,
    translation: Option<&super::translate::TranslationSession>,
    frame: Vec<u8>,
) -> Result<(), ConnectionError> {
    queue_game_frame(writer, translation, frame)?;
    Ok(writer.flush().await?)
}

/// Eternal: [`write_game_frame`] without the send.
fn queue_game_frame(
    writer: &mut RawWriter,
    translation: Option<&super::translate::TranslationSession>,
    frame: Vec<u8>,
) -> Result<(), ConnectionError> {
    let frames = match translation {
        Some(t) if t.translates_outbound() => t.translate_outbound_game_frame(frame),
        _ => vec![frame],
    };
    for frame in frames {
        writer.queue(&frame)?;
    }
    Ok(())
}

/// Writes a packet configuration shares with the game phase.
async fn write_config_packet(conn: &mut Conn, packet: &GamePacket) -> Result<(), ConnectionError> {
    let frame = packet
        .encode_in(Phase::Configuration)
        .unwrap_or_else(|| panic!("{} isn't a configuration packet", packet.name()));
    write_config_frame(conn, frame).await
}

/// Writes one native-layout configuration frame, translating it for other
/// wire versions (767 down: id remaps, suppression of packets the wire version
/// lacks, and the few layout rewrites in `translate_outbound_config_frame`).
async fn write_config_frame(conn: &mut Conn, frame: Vec<u8>) -> Result<(), ConnectionError> {
    let frame = match conn
        .translation
        .as_deref()
        .filter(|t| t.translates_config())
    {
        Some(t) => match t.translate_outbound_config_frame(frame) {
            Some(frame) => frame,
            None => return Ok(()),
        },
        None => frame,
    };
    Ok(conn.writer.write(&frame).await?)
}

/// What the Disconnected screen says: short and plain, picked by the error's
/// kind rather than its (platform-worded) text; the full error is logged.
fn friendly_error_reason(err: &ConnectionError) -> String {
    use std::io::ErrorKind as K;
    fn io_reason(e: &std::io::Error) -> String {
        match e.kind() {
            K::ConnectionRefused => {
                "Connection refused. The server may be offline, or the address or port is wrong."
                    .into()
            }
            K::TimedOut | K::WouldBlock => {
                "Connection timed out. The server didn't answer; check the address and your connection."
                    .into()
            }
            K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe | K::UnexpectedEof => {
                "The server closed the connection.".into()
            }
            K::NetworkUnreachable | K::HostUnreachable | K::NetworkDown | K::AddrNotAvailable => {
                "Can't reach the server. Check your internet connection.".into()
            }
            K::NotFound => "Unknown host. Check the server address.".into(),
            K::PermissionDenied => {
                "The connection was blocked, perhaps by a firewall or antivirus.".into()
            }
            _ => {
                let text = e.to_string();
                let lower = text.to_ascii_lowercase();
                if lower.contains("no addresses") || lower.contains("lookup") || lower.contains("resolve") {
                    "Unknown host. Check the server address.".into()
                } else {
                    format!("Couldn't connect: {text}")
                }
            }
        }
    }
    match err {
        ConnectionError::Connect(e) | ConnectionError::Write(e) => io_reason(e),
        ConnectionError::InvalidAddress(e) => {
            let lower = e.to_ascii_lowercase();
            if lower.contains("lookup")
                || lower.contains("no addresses")
                || lower.contains("resolve")
            {
                "Unknown host. Check the server address.".into()
            } else {
                "That server address isn't valid.".into()
            }
        }
        ConnectionError::Read(_) | ConnectionError::Decode(_) => {
            "Lost connection: the server sent something the client couldn't read.".into()
        }
        // Vanilla's `disconnect.loginFailedInfo`.
        ConnectionError::Auth(e) => format!("Failed to log in: {e}"),
        ConnectionError::Encryption(_) => {
            "Couldn't set up a secure connection with the server.".into()
        }
        ConnectionError::Unjoinable(kind) => {
            format!("Eternal Client can't join {kind} servers yet.")
        }
        // The server's own words, as vanilla shows them.
        ConnectionError::Disconnected(reason) => reason.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use pomme_protocol::version::NATIVE;

    use super::*;

    #[test]
    fn disconnect_reasons_go_by_error_kind_not_platform_wording() {
        let io =
            |kind, text: &str| ConnectionError::Connect(std::io::Error::new(kind, text.to_owned()));
        // Windows' wording for a refused connection.
        let windows = io(
            std::io::ErrorKind::ConnectionRefused,
            "No connection could be made because the target machine actively refused it. (os error 10061)",
        );
        assert!(friendly_error_reason(&windows).starts_with("Connection refused."));
        assert!(
            friendly_error_reason(&io(std::io::ErrorKind::TimedOut, "x"))
                .starts_with("Connection timed out.")
        );
        assert_eq!(
            friendly_error_reason(&ConnectionError::InvalidAddress(
                "failed to lookup address information".into()
            )),
            "Unknown host. Check the server address."
        );
        assert_eq!(
            friendly_error_reason(&ConnectionError::Disconnected("You are banned".into())),
            "You are banned"
        );
    }

    /// Clientbound packet `name` of `phase`: its id, then `payload`.
    fn frame(phase: Phase, name: &str, payload: &[u8]) -> Vec<u8> {
        frame_in(NATIVE.protocol, phase, name, payload)
    }

    /// The pipe tests' server speaks 26.3, as the integrated server does,
    /// with the classic login they script.
    const PIPE: i32 = pomme_protocol::login::CLASSIC_PROTOCOL;

    fn frame_in(protocol: i32, phase: Phase, name: &str, payload: &[u8]) -> Vec<u8> {
        let id =
            PacketTable::for_protocol(protocol)
                .unwrap()
                .id(phase, Direction::Clientbound, name);
        let mut frame = Vec::new();
        pomme_protocol::wire::write_varint(&mut frame, id.unwrap());
        frame.extend(payload);
        frame
    }

    /// Game-phase `update_tags` and `start_configuration` read raw, from the
    /// game's own `update_tags`.
    #[test]
    fn game_tags_and_start_configuration_read_raw() {
        let additions = "minecraft:pause_screen_additions".to_owned();
        let update = frame(
            Phase::Game,
            "update_tags",
            &pomme_protocol::vanilla_fixtures::case("update_tags/two_registries"),
        );
        let tags = crate::net::read_raw_frame(&update, pomme_protocol::tags::read)
            .unwrap()
            .unwrap();
        let expected: Tags = [
            (
                "minecraft:block".to_owned(),
                [
                    ("minecraft:logs".to_owned(), vec![1, 300]),
                    ("minecraft:empty".to_owned(), vec![]),
                ]
                .into(),
            ),
            (
                DIALOG_REGISTRY.to_owned(),
                [(additions.clone(), vec![2])].into(),
            ),
        ]
        .into();
        assert_eq!(tags, expected);
        assert!(crate::net::read_raw_frame(&update, START_CONFIGURATION).is_none());

        assert_eq!(
            registry_tags(&tags, DIALOG_REGISTRY),
            Some([(additions, vec![2])].into())
        );
        let (tx, rx) = crossbeam_channel::unbounded();
        forward_tags(&tx, &tags);
        assert!(rx.try_iter().any(|event| matches!(
            event,
            NetworkEvent::BlockTags { tags } if tags.contains(&("minecraft:logs".to_owned(), vec![1, 300]))
        )));

        assert!(matches!(
            crate::net::read_raw_frame(
                &frame(Phase::Game, "start_configuration", &[]),
                START_CONFIGURATION
            ),
            Some(Ok(()))
        ));
    }

    /// A server that accepts pomme's known-pack claim sends the biomes as ids
    /// alone; the climate the mesher colours with then comes entirely from the
    /// embedded elements.
    #[test]
    fn filled_biome_entries_carry_their_climate() {
        use pomme_registry::identifier::Identifier;

        let holder = crate::net::known_packs::filled_holder(NATIVE.protocol, "worldgen/biome")
            .expect("biomes fill");
        let plains_id = biome_registry(&holder)
            .expect("biomes")
            .map
            .get_index_of(&Identifier::new("minecraft:plains"))
            .expect("plains biome") as u32;

        let plains = &extract_biome_climate(&holder)[&plains_id];
        assert_eq!(plains.temperature, 0.8);
        assert_eq!(plains.downfall, 0.4);
    }

    /// 762 (1.19.4) is not a supported version at all, so it never gains a
    /// wire translation; 775 has one.
    #[test]
    fn a_proxy_echoing_the_status_protocol_is_joined_natively() {
        // Launched as 26.4, a multi-version proxy answers the status request
        // with the protocol it was asked in: the native one, which the
        // servers behind it accept.
        let native = NATIVE.protocol;
        assert_eq!(crate::net::resolve::status_protocol(), native);
        assert_eq!(resolve_wire(Some(native), 778), Ok(native));
        // A plain 26.4 server answers with its own protocol.
        assert_eq!(resolve_wire(Some(778), 778), Ok(778));
    }

    #[test]
    fn resolve_wire_gates_unjoinable_versions() {
        let native = NATIVE.protocol;
        // Launched as the native version.
        assert_eq!(resolve_wire(Some(775), native), Ok(775));
        assert_eq!(resolve_wire(Some(762), native), Ok(native));
        assert_eq!(resolve_wire(None, native), Ok(native));
        // Launched as the newest listed version, which need not be native.
        let latest = pomme_protocol::version::LATEST.protocol;
        assert_eq!(resolve_wire(Some(native), latest), Ok(native));
        if pomme_protocol::version::joinable(latest) {
            assert_eq!(resolve_wire(None, latest), Ok(latest));
        }
        // An untranslated launched version is refused whatever the probe
        // yielded, unless the server itself speaks a joinable protocol.
        assert_eq!(resolve_wire(None, 762), Err(762));
        assert_eq!(resolve_wire(Some(762), 762), Err(762));
        assert_eq!(resolve_wire(Some(native), 762), Ok(native));
        // A staged version (tables embedded, not yet in TRANSLATED) is
        // refused when launched and adopted around when the server is
        // joinable.
        for v in pomme_protocol::version::VERSIONS {
            if pomme_protocol::PacketTable::for_protocol(v.protocol).is_some()
                && !pomme_protocol::version::joinable(v.protocol)
            {
                assert_eq!(
                    resolve_wire(Some(v.protocol), native),
                    Ok(native),
                    "{}",
                    v.name
                );
                assert_eq!(
                    resolve_wire(None, v.protocol),
                    Err(v.protocol),
                    "{}",
                    v.name
                );
            }
        }
    }

    /// A remote join selects the block protocol before it opens the
    /// connection, so configuration-phase tags already use that table. The
    /// port is closed, so a selection after connecting never happens.
    #[tokio::test]
    async fn remote_join_selects_the_protocol_before_connecting() {
        let _session = eternal_core::version::session_test_lock();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = listener.local_addr().unwrap().to_string();
        drop(listener);
        let (event_tx, event_rx) = crossbeam_channel::bounded(4096);
        let (packet_tx, packet_rx) = mpsc::unbounded_channel();
        let joined = connect_to_server(
            ConnectArgs {
                transport: Transport::Remote {
                    server,
                    protocol: Some(NATIVE.protocol),
                },
                username: "Steve".to_owned(),
                uuid: uuid::Uuid::nil(),
                access_token: None,
                view_distance: 8,
                chat_options: eternal_game::client_options::ChatOptions::default(),
                skin_options: eternal_game::client_options::SkinOptions::default(),
                cookies: Default::default(),
                transferred: false,
            },
            event_tx,
            packet_tx,
            packet_rx,
        )
        .await;

        assert!(joined.is_err());
        assert!(matches!(
            event_rx.try_recv(),
            Ok(NetworkEvent::ProtocolSelected { protocol }) if protocol == NATIVE.protocol
        ));
    }

    #[tokio::test]
    async fn joins_an_integrated_server_over_the_pipe() {
        joins_over_the_pipe(false).await;
    }

    /// The server asks for encryption without authentication: everything
    /// after the client's key is encrypted both ways.
    #[tokio::test]
    async fn joins_a_server_that_turns_encryption_on() {
        joins_over_the_pipe(true).await;
    }

    /// The whole join over an in-memory pipe, against a peer that sends only
    /// the frames the client actually requires: the hello when `encrypted`,
    /// login finished, then finish configuration. No registry data and no
    /// compression.
    async fn joins_over_the_pipe(encrypted: bool) {
        let _session = eternal_core::version::session_test_lock();
        use pomme_protocol::codec::Reader;
        use pomme_protocol::wire::{write_utf, write_varint};
        use uuid::Uuid;

        use crate::net::conn::memory_pipes;

        /// The payload of the next packet the client sent, which is `name`
        /// of `phase`.
        async fn sent(peer: &mut Conn, phase: Phase, name: &str) -> Vec<u8> {
            let frame = peer.reader.read().await.unwrap();
            let mut r = Reader::new(&frame);
            assert_eq!(
                PacketTable::for_protocol(PIPE).unwrap().name_of(
                    phase,
                    Direction::Serverbound,
                    r.varint().unwrap()
                ),
                Some(name)
            );
            frame[r.pos()..].to_vec()
        }

        async fn send(peer: &mut Conn, phase: Phase, name: &str, payload: &[u8]) {
            peer.writer
                .write(&frame_in(PIPE, phase, name, payload))
                .await
                .unwrap();
        }

        fn byte_array(out: &mut Vec<u8>, bytes: &[u8]) {
            write_varint(out, bytes.len() as u32);
            out.extend(bytes);
        }

        let (client_end, server_end) = memory_pipes();
        let mut peer = Conn::from_memory(server_end);

        let (event_tx, event_rx) = crossbeam_channel::bounded(4096);
        let (packet_tx, packet_rx) = mpsc::unbounded_channel();

        let client = tokio::spawn(connect_to_server(
            ConnectArgs {
                transport: Transport::Memory {
                    end: client_end,
                    protocol: PIPE,
                },
                username: "Steve".to_owned(),
                uuid: Uuid::nil(),
                access_token: None,
                view_distance: 8,
                chat_options: eternal_game::client_options::ChatOptions::default(),
                skin_options: eternal_game::client_options::SkinOptions::default(),
                cookies: Default::default(),
                transferred: false,
            },
            event_tx,
            packet_tx,
            packet_rx,
        ));

        let intention = sent(&mut peer, Phase::Handshake, "intention").await;
        assert_eq!(Reader::new(&intention).var_i32(), Ok(PIPE));
        let hello = sent(&mut peer, Phase::Login, "hello").await;
        assert_eq!(Reader::new(&hello).utf(16), Ok("Steve"));

        if encrypted {
            let server = crate::net::crypt::ServerKey::new();
            let challenge = [7, 3, 9, 1];
            // An empty server id, the key, the challenge, and no
            // authentication.
            let mut hello = vec![0];
            byte_array(&mut hello, &server.public_key);
            byte_array(&mut hello, &challenge);
            hello.push(0);
            send(&mut peer, Phase::Login, "hello", &hello).await;

            let key = sent(&mut peer, Phase::Login, "key").await;
            let mut r = Reader::new(&key);
            let secret = server.decrypt(r.byte_array(256).unwrap());
            assert_eq!(server.decrypt(r.byte_array(256).unwrap()), challenge);
            peer.set_encryption_key(secret.try_into().unwrap());
        }

        // Steve's profile with no properties, then the session id.
        let mut finished = Uuid::nil().as_bytes().to_vec();
        write_utf(&mut finished, "Steve");
        finished.push(0);
        finished.extend(Uuid::nil().as_bytes());
        send(&mut peer, Phase::Login, "login_finished", &finished).await;

        sent(&mut peer, Phase::Login, "login_acknowledged").await;
        let brand = sent(&mut peer, Phase::Configuration, "custom_payload").await;
        assert_eq!(Reader::new(&brand).identifier(), Ok("minecraft:brand"));
        let information = sent(&mut peer, Phase::Configuration, "client_information").await;
        let mut r = Reader::new(&information);
        r.utf(16).unwrap();
        assert_eq!(r.u8(), Ok(8), "the view distance");

        send(&mut peer, Phase::Configuration, "finish_configuration", &[]).await;
        sent(&mut peer, Phase::Configuration, "finish_configuration").await;

        // Protocol selection and the end of login precede configuration; the
        // remaining events arrive as soon as configuration ends, before any
        // game packet.
        let events: Vec<_> = std::iter::from_fn(|| event_rx.recv().ok())
            .take(4)
            .collect();
        assert!(
            matches!(events[0], NetworkEvent::ProtocolSelected { protocol } if protocol == PIPE)
        );
        assert!(matches!(events[1], NetworkEvent::LoggedIn));
        assert!(matches!(events[2], NetworkEvent::BiomeColors { .. }));
        assert!(matches!(events[3], NetworkEvent::Connected));

        client.abort();
        eternal_core::version::clear_session_protocol();
    }
    /// A server stores a cookie in configuration and again in play, asks for
    /// both back, then sends `transfer`: the client answers from its map and
    /// reports the transfer with the cookies and its handshake intent.
    #[test]
    fn a_transfer_carries_cookies_to_the_event() {
        let _session = eternal_core::version::session_test_lock();
        use pomme_protocol::codec::Reader;
        use pomme_protocol::wire::{write_utf, write_varint};

        use crate::net::conn::memory_pipes;
        use crate::net::cookies::Cookies;

        async fn next(peer: &mut Conn, phase: Phase) -> (String, Vec<u8>) {
            let frame = peer.reader.read().await.unwrap();
            let mut r = Reader::new(&frame);
            let id = r.varint().unwrap();
            let name = PacketTable::for_protocol(PIPE)
                .unwrap()
                .name_of(phase, Direction::Serverbound, id)
                .unwrap()
                .to_owned();
            (name, frame[r.pos()..].to_vec())
        }
        async fn until(peer: &mut Conn, phase: Phase, wanted: &str) -> Vec<u8> {
            loop {
                let (name, body) = next(peer, phase).await;
                if name == wanted {
                    return body;
                }
            }
        }
        fn store(key: &str, bytes: &[u8]) -> Vec<u8> {
            let mut body = Vec::new();
            write_utf(&mut body, key);
            write_varint(&mut body, bytes.len() as u32);
            body.extend(bytes);
            body
        }
        fn utf(s: &str) -> Vec<u8> {
            let mut b = Vec::new();
            write_utf(&mut b, s);
            b
        }

        let rt = tokio::runtime::Runtime::new().unwrap();
        let (client_end, server_end) = memory_pipes();
        let mut peer = Conn::from_memory(server_end);
        // The first connection already holds a cookie from an earlier hop.
        let carried = Cookies::default();
        carried.store("eternal:old".into(), vec![4, 5]);
        let handle = spawn_connection(
            &rt,
            ConnectArgs {
                transport: Transport::Memory {
                    end: client_end,
                    protocol: PIPE,
                },
                username: "Steve".to_owned(),
                uuid: uuid::Uuid::nil(),
                access_token: None,
                view_distance: 8,
                chat_options: eternal_game::client_options::ChatOptions::default(),
                skin_options: eternal_game::client_options::SkinOptions::default(),
                cookies: carried,
                transferred: true,
            },
        );

        rt.block_on(async {
            let intention = until(&mut peer, Phase::Handshake, "intention").await;
            let mut r = Reader::new(&intention);
            r.var_i32().unwrap();
            r.utf(255).unwrap();
            r.u16().unwrap();
            assert_eq!(r.varint(), Ok(3), "the transfer intent");
            until(&mut peer, Phase::Login, "hello").await;

            let mut finished = uuid::Uuid::nil().as_bytes().to_vec();
            write_utf(&mut finished, "Steve");
            finished.push(0);
            finished.extend(uuid::Uuid::nil().as_bytes());
            // A login-phase request is answered from the carried cookie.
            peer.writer
                .write(&frame_in(
                    PIPE,
                    Phase::Login,
                    "cookie_request",
                    &utf("eternal:old"),
                ))
                .await
                .unwrap();
            let answer = until(&mut peer, Phase::Login, "cookie_response").await;
            assert_eq!(answer, [utf("eternal:old"), vec![1, 2, 4, 5]].concat());
            peer.writer
                .write(&frame_in(PIPE, Phase::Login, "login_finished", &finished))
                .await
                .unwrap();
            until(&mut peer, Phase::Login, "login_acknowledged").await;

            let cfg = |name: &str, body: &[u8]| frame_in(PIPE, Phase::Configuration, name, body);
            peer.writer
                .write(&cfg("store_cookie", &store("eternal:cfg", &[1])))
                .await
                .unwrap();
            peer.writer
                .write(&cfg("cookie_request", &utf("eternal:cfg")))
                .await
                .unwrap();
            let answer = until(&mut peer, Phase::Configuration, "cookie_response").await;
            assert_eq!(answer, [utf("eternal:cfg"), vec![1, 1, 1]].concat());
            peer.writer
                .write(&cfg("cookie_request", &utf("eternal:none")))
                .await
                .unwrap();
            let answer = until(&mut peer, Phase::Configuration, "cookie_response").await;
            assert_eq!(answer, [utf("eternal:none"), vec![0]].concat());
            peer.writer
                .write(&cfg("finish_configuration", &[]))
                .await
                .unwrap();
            until(&mut peer, Phase::Configuration, "finish_configuration").await;

            let game = |name: &str, body: &[u8]| frame_in(PIPE, Phase::Game, name, body);
            peer.writer
                .write(&game("store_cookie", &store("eternal:game", &[9, 9])))
                .await
                .unwrap();
            peer.writer
                .write(&game("cookie_request", &utf("eternal:game")))
                .await
                .unwrap();
            let answer = until(&mut peer, Phase::Game, "cookie_response").await;
            assert_eq!(answer, [utf("eternal:game"), vec![1, 2, 9, 9]].concat());
            let mut body = utf("next.example.com");
            write_varint(&mut body, 25570);
            peer.writer.write(&game("transfer", &body)).await.unwrap();
        });

        let transfer = std::iter::from_fn(|| handle.event_rx.recv().ok())
            .find_map(|event| match event {
                NetworkEvent::Transfer {
                    host,
                    port,
                    cookies,
                } => Some((host, port, cookies)),
                _ => None,
            })
            .expect("a transfer event");
        assert_eq!(transfer.0, "next.example.com");
        assert_eq!(transfer.1, 25570);
        assert_eq!(transfer.2.get("eternal:old"), Some(vec![4, 5]));
        assert_eq!(transfer.2.get("eternal:cfg"), Some(vec![1]));
        assert_eq!(transfer.2.get("eternal:game"), Some(vec![9, 9]));
        eternal_core::version::clear_session_protocol();
    }
}
