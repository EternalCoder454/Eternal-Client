//! Eternal: the Eternal Friends provider (`docs/eternal/FRIENDS_PLAN.md`).
//!
//! Signing in proves the account to the friends server without giving it the
//! access token: the server hands out a challenge, the client joins Mojang's
//! session server with it (as for any online-mode server), and the friends
//! server checks Mojang's `hasJoined`. Then one WebSocket carries lists,
//! presence and invites; it reconnects with backoff and jitter.
//!
//! Live since 2026-12-16 (`friends.eterneon.net`). `ETERNAL_FRIENDS_URL`
//! points it at another server (a local test one); unit tests and
//! test-harness builds reach no server unless it is set.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use eternal_friends_proto::{
    Activity, ChallengeRequest, ChallengeResponse, ClientMessage, Friend, Player, Privacy,
    ServerMessage, Status, VerifyRequest, VerifyResponse, hyphenate_uuid,
};
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use super::{FriendsProvider, FriendsShared};
use crate::ui::friends::{FriendLists, FriendStatus, FriendView, FriendsState, HostedRoom};

/// Eternal: on since `friends.eterneon.net` came up (2026-12-16).
pub const LIVE: bool = true;
const PRODUCTION_URL: &str = "https://friends.eterneon.net";

/// Where the friends server is, or None while it isn't live.
pub fn service_url() -> Option<String> {
    if let Ok(url) = std::env::var("ETERNAL_FRIENDS_URL")
        && !url.trim().is_empty()
    {
        return Some(url.trim().trim_end_matches('/').to_owned());
    }
    // Tests never sign in to the real service.
    if cfg!(any(test, feature = "test-harness")) {
        return None;
    }
    LIVE.then(|| PRODUCTION_URL.to_owned())
}

/// The account the provider signs in as.
#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    pub access_token: String,
    /// Undashed, as the menu keeps it.
    pub uuid: String,
    pub username: String,
}

/// The connection, shared by every provider built for the same account: the
/// menu builds a provider per call.
struct Connection {
    account: Account,
    commands: mpsc::UnboundedSender<ClientMessage>,
    task: tokio::task::JoinHandle<()>,
    /// The last presence sent, so only changes go out.
    last_presence: Option<(Privacy, Option<Activity>)>,
    /// The last presence word the game posted, so a shared world's changes
    /// can be sent between its posts.
    last_status: &'static str,
}

static CONNECTION: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();

fn connection() -> &'static Mutex<Option<Connection>> {
    CONNECTION.get_or_init(|| Mutex::new(None))
}

pub struct EternalProvider {
    rt: Arc<tokio::runtime::Runtime>,
    url: String,
    account: Account,
    shared: FriendsShared,
}

impl EternalProvider {
    pub fn new(
        rt: Arc<tokio::runtime::Runtime>,
        url: String,
        account: Account,
        shared: FriendsShared,
    ) -> Self {
        Self {
            rt,
            url,
            account,
            shared,
        }
    }

    /// Starts the connection for this account, replacing one for another.
    fn ensure_running(&self) {
        let mut slot = connection().lock();
        if slot
            .as_ref()
            .is_some_and(|c| c.account == self.account && !c.task.is_finished())
        {
            return;
        }
        if let Some(old) = slot.take() {
            old.task.abort();
        }
        let (tx, rx) = mpsc::unbounded_channel();
        if matches!(
            *self.shared.data.read(),
            FriendsState::Idle | FriendsState::Failed(_)
        ) {
            *self.shared.data.write() = FriendsState::Loading;
        }
        let task = self.rt.spawn(run(
            self.url.clone(),
            self.account.clone(),
            self.shared.clone(),
            Arc::clone(&self.rt),
            rx,
        ));
        *slot = Some(Connection {
            account: self.account.clone(),
            commands: tx,
            task,
            last_presence: None,
            last_status: "ONLINE",
        });
    }

    fn send(&self, msg: ClientMessage) {
        self.ensure_running();
        if let Some(c) = connection().lock().as_ref() {
            let _ = c.commands.send(msg);
        }
    }
}

/// Sends `msg` on the running connection; false when there is none.
pub(crate) fn send_command(msg: ClientMessage) -> bool {
    connection()
        .lock()
        .as_ref()
        .is_some_and(|c| !c.task.is_finished() && c.commands.send(msg).is_ok())
}

/// The presence for the game's word, or the world we share.
fn presence_for(status: &'static str) -> (Privacy, Option<Activity>) {
    let activity = match super::sharing::hosted() {
        Some(h) => Some(Activity::HostedWorld {
            room_id: h.room_id,
            world_name: h.world_name,
            players: h.guests.saturating_add(1),
            max_players: h.max_guests.saturating_add(1),
        }),
        None => activity_for(status),
    };
    (Privacy::All, activity)
}

/// Sends the presence again if sharing changed it (started, stopped, a
/// guest came or went).
pub(crate) fn push_presence() {
    let mut slot = connection().lock();
    let Some(c) = slot.as_mut() else { return };
    let presence = presence_for(c.last_status);
    if c.last_presence.as_ref() == Some(&presence) {
        return;
    }
    let _ = c.commands.send(ClientMessage::SetPresence {
        privacy: presence.0,
        activity: presence.1.clone(),
    });
    c.last_presence = Some(presence);
}

/// Stops the connection (signing out, or another backend chosen).
pub fn stop() {
    if let Some(c) = connection().lock().take() {
        c.task.abort();
    }
}

impl FriendsProvider for EternalProvider {
    fn id(&self) -> &'static str {
        "eternal"
    }

    fn refresh(&self) {
        // The server sends a fresh snapshot on every change and on connect.
        self.ensure_running();
    }

    fn post_status(&self, status: &'static str) {
        self.ensure_running();
        let presence = presence_for(status);
        let mut slot = connection().lock();
        let Some(c) = slot.as_mut() else { return };
        c.last_status = status;
        if c.last_presence.as_ref() == Some(&presence) {
            return;
        }
        let _ = c.commands.send(ClientMessage::SetPresence {
            privacy: presence.0,
            activity: presence.1.clone(),
        });
        c.last_presence = Some(presence);
    }

    fn send_request(&self, username: String) {
        self.send(ClientMessage::SendFriendRequest { username });
    }

    fn accept_request(&self, uuid: String) {
        self.send(ClientMessage::AcceptRequest {
            uuid: hyphenate_uuid(&uuid),
        });
    }

    fn decline_request(&self, uuid: String) {
        self.send(ClientMessage::DeclineRequest {
            uuid: hyphenate_uuid(&uuid),
        });
    }

    fn cancel_request(&self, uuid: String) {
        self.send(ClientMessage::CancelRequest {
            uuid: hyphenate_uuid(&uuid),
        });
    }

    fn remove_friend(&self, uuid: String) {
        self.send(ClientMessage::RemoveFriend {
            uuid: hyphenate_uuid(&uuid),
        });
    }
}

/// Vanilla's presence words (`online::PresencePoster`) as an activity.
fn activity_for(status: &str) -> Option<Activity> {
    Some(match status {
        "PLAYING_OFFLINE" | "PLAYING_HOSTED_SERVER" => Activity::Singleplayer,
        s if s.starts_with("PLAYING") => Activity::Multiplayer {
            server_name: String::new(),
            server_addr: None,
            joinable: false,
        },
        _ => Activity::Menus,
    })
}

/// How the Friends screen shows a friend's presence.
fn status_of(status: Status, activity: &Option<Activity>) -> FriendStatus {
    match (status, activity) {
        (Status::Offline, _) => FriendStatus::Offline,
        (Status::Online, Some(Activity::Singleplayer)) => FriendStatus::PlayingOffline,
        (Status::Online, Some(Activity::Multiplayer { .. })) => FriendStatus::PlayingServer,
        (Status::Online, Some(Activity::HostedWorld { .. })) => FriendStatus::PlayingHostedServer,
        (Status::Online, _) => FriendStatus::Online,
    }
}

fn undashed(uuid: &str) -> String {
    uuid.replace('-', "")
}

fn view(p: Player) -> FriendView {
    FriendView {
        name: p.username,
        uuid: undashed(&p.uuid),
        status: FriendStatus::Offline,
        hosting: None,
    }
}

/// The world a friend shares, from their presence.
fn hosting_of(status: Status, activity: &Option<Activity>) -> Option<HostedRoom> {
    match (status, activity) {
        (
            Status::Online,
            Some(Activity::HostedWorld {
                room_id,
                world_name,
                players,
                max_players,
            }),
        ) => Some(HostedRoom {
            room_id: room_id.clone(),
            world_name: world_name.clone(),
            players: *players,
            max_players: *max_players,
        }),
        _ => None,
    }
}

fn friend_view(f: Friend) -> FriendView {
    FriendView {
        status: status_of(f.status, &f.activity),
        hosting: hosting_of(f.status, &f.activity),
        name: f.username,
        uuid: undashed(&f.uuid),
    }
}

/// Applies one server message to the screen's state.
fn apply(shared: &FriendsShared, rt: &tokio::runtime::Runtime, msg: ServerMessage) {
    match msg {
        ServerMessage::Snapshot {
            friends,
            incoming,
            outgoing,
            blocked: _,
        } => {
            let lists = FriendLists {
                friends: friends.into_iter().map(friend_view).collect(),
                incoming: incoming.into_iter().map(view).collect(),
                outgoing: outgoing.into_iter().map(view).collect(),
            };
            for v in lists
                .friends
                .iter()
                .chain(&lists.incoming)
                .chain(&lists.outgoing)
            {
                crate::ui::friends::fetch_face(rt, v.uuid.clone(), &shared.faces);
            }
            let friend_uuids: Vec<String> = lists.friends.iter().map(|f| f.uuid.clone()).collect();
            for f in &lists.friends {
                super::chat::name_friend(&f.uuid, &f.name);
            }
            *shared.data.write() = FriendsState::Loaded(lists);
            super::chat::after_snapshot(&friend_uuids);
        }
        ServerMessage::PresenceUpdate {
            uuid,
            status,
            activity,
        } => {
            let uuid = undashed(&uuid);
            if let FriendsState::Loaded(lists) = &mut *shared.data.write()
                && let Some(f) = lists.friends.iter_mut().find(|f| f.uuid == uuid)
            {
                f.status = status_of(status, &activity);
                f.hosting = hosting_of(status, &activity);
            }
        }
        ServerMessage::Error { ref message, .. } => {
            super::sharing::on_message(&msg);
            *shared.error.write() = Some(message.clone());
        }
        // Shared worlds and invites (`super::sharing`).
        ServerMessage::InviteReceived { .. }
        | ServerMessage::RelayRoomReady { .. }
        | ServerMessage::RelayJoinReady { .. } => super::sharing::on_message(&msg),
        // Lists change by snapshot.
        ServerMessage::RequestReceived { .. } | ServerMessage::FriendRemoved { .. } => {}
        // Direct and group chat (`super::chat`).
        ServerMessage::DirectMessageReceived { .. }
        | ServerMessage::DirectMessageSent { .. }
        | ServerMessage::DirectMessageRejected { .. }
        | ServerMessage::DirectHistory { .. }
        | ServerMessage::UnreadCounts { .. }
        | ServerMessage::GroupList { .. }
        | ServerMessage::GroupUpdated { .. }
        | ServerMessage::GroupRemoved { .. }
        | ServerMessage::GroupMessageReceived { .. }
        | ServerMessage::GroupMessageSent { .. }
        | ServerMessage::GroupMessageRejected { .. }
        | ServerMessage::GroupHistory { .. }
        | ServerMessage::GroupUnreadCounts { .. }
        | ServerMessage::IdentityKeys { .. }
        | ServerMessage::IdentityKeyUpdated { .. } => super::chat::on_message(msg),
    }
}

/// Signs in: challenge, Mojang join, verify. Returns the session token.
async fn sign_in(http: &reqwest::Client, url: &str, account: &Account) -> Result<String, String> {
    let challenge: ChallengeResponse = http
        .post(format!("{url}/v1/auth/challenge"))
        .json(&ChallengeRequest {
            uuid: hyphenate_uuid(&account.uuid),
            username: account.username.clone(),
        })
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("friends server unreachable: {e}"))?
        .json()
        .await
        .map_err(|e| format!("friends server: {e}"))?;
    let uuid = uuid::Uuid::parse_str(&account.uuid).map_err(|e| e.to_string())?;
    eternal_net_client::net::session::join(&account.access_token, &uuid, &challenge.server_id)
        .await?;
    let verified: VerifyResponse = http
        .post(format!("{url}/v1/auth/verify"))
        .json(&VerifyRequest {
            username: account.username.clone(),
            server_id: challenge.server_id,
        })
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("friends sign-in refused: {e}"))?
        .json()
        .await
        .map_err(|e| format!("friends server: {e}"))?;
    Ok(verified.token)
}

fn tls() -> Option<tokio_tungstenite::Connector> {
    use rustls_platform_verifier::ConfigVerifierExt;
    rustls::ClientConfig::with_platform_verifier()
        .ok()
        .map(|c| tokio_tungstenite::Connector::Rustls(Arc::new(c)))
}

/// Our own profile id, undashed, while signed in (chat tells our lines from
/// others' by it).
static ME: parking_lot::Mutex<String> = parking_lot::Mutex::new(String::new());

/// Whether `uuid` (dashed or not) is the signed-in player.
pub(crate) fn is_me(uuid: &str) -> bool {
    let me = ME.lock();
    !me.is_empty() && undashed(uuid).eq_ignore_ascii_case(&me)
}

/// The connection's life: sign in, connect, pass messages both ways, and on
/// a drop wait (1 s doubling to a minute, with jitter) and go again.
async fn run(
    url: String,
    account: Account,
    shared: FriendsShared,
    rt: Arc<tokio::runtime::Runtime>,
    mut commands: mpsc::UnboundedReceiver<ClientMessage>,
) {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap_or_default();
    let mut token: Option<String> = None;
    let mut backoff = Duration::from_secs(1);
    *ME.lock() = undashed(&account.uuid).to_ascii_lowercase();
    super::chat::init_identity(&account.uuid);
    loop {
        if token.is_none() {
            match sign_in(&http, &url, &account).await {
                Ok(t) => token = Some(t),
                Err(e) => {
                    tracing::debug!("Eternal Friends sign-in failed: {e}");
                    *shared.data.write() = FriendsState::Failed(e);
                }
            }
        }
        if let Some(t) = &token {
            let ws_url = format!("{}/v1/ws", url.replacen("http", "ws", 1));
            match ws_url.into_client_request() {
                Ok(mut req) => {
                    if let Ok(v) = format!("Bearer {t}").parse() {
                        req.headers_mut().insert("authorization", v);
                    }
                    // Eternal: bounded, so a network that swallows the
                    // connection can't leave Friends on "Loading" forever.
                    let connected = tokio::time::timeout(
                        Duration::from_secs(15),
                        tokio_tungstenite::connect_async_tls_with_config(req, None, false, tls()),
                    )
                    .await
                    .unwrap_or_else(|_| {
                        Err(tokio_tungstenite::tungstenite::Error::Io(
                            std::io::Error::new(
                                std::io::ErrorKind::TimedOut,
                                "the connection timed out",
                            ),
                        ))
                    });
                    match connected {
                        Ok((ws, _)) => {
                            backoff = Duration::from_secs(1);
                            super::chat::connection_started();
                            let (mut sink, mut stream) = ws.split();
                            // Eternal: a ping every 30 s, and a connection
                            // silent for 90 s is dropped and remade; after a
                            // router's idle drop it stayed half-open, missing
                            // messages, until a send failed.
                            let mut keepalive = tokio::time::interval(Duration::from_secs(30));
                            keepalive.tick().await;
                            let mut heard = tokio::time::Instant::now();
                            loop {
                                tokio::select! {
                                    cmd = commands.recv() => {
                                        let Some(cmd) = cmd else { return };
                                        let Ok(text) = serde_json::to_string(&cmd) else { continue };
                                        if sink.send(Message::Text(text.into())).await.is_err() {
                                            break;
                                        }
                                    }
                                    _ = keepalive.tick() => {
                                        if heard.elapsed() > Duration::from_secs(90) {
                                            tracing::info!("Eternal Friends: the connection went quiet; reconnecting");
                                            break;
                                        }
                                        if sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                                            break;
                                        }
                                    }
                                    frame = stream.next() => {
                                        heard = tokio::time::Instant::now();
                                        match frame {
                                            Some(Ok(Message::Text(text))) => {
                                                if let Ok(msg) = serde_json::from_str::<ServerMessage>(&text) {
                                                    apply(&shared, &rt, msg);
                                                }
                                            }
                                            Some(Ok(_)) => {}
                                            _ => break,
                                        }
                                    }
                                }
                            }
                        }
                        // A refused upgrade most likely means the session
                        // ended: signed in again after the wait (Eternal: it
                        // retried at once, and each sign-in calls Mojang's
                        // session server, which then rate-limited joins).
                        Err(tokio_tungstenite::tungstenite::Error::Http(r))
                            if r.status() == 401 =>
                        {
                            token = None;
                        }
                        Err(e) => {
                            tracing::info!("Eternal Friends connection failed: {e}");
                            // Eternal: shown, where nothing has loaded yet
                            // (a list already showing stays while retrying).
                            let mut data = shared.data.write();
                            if !matches!(*data, FriendsState::Loaded(_)) {
                                *data = FriendsState::Failed(format!(
                                    "Couldn't reach Eternal Friends ({e})"
                                ));
                            }
                        }
                    }
                }
                Err(e) => {
                    *shared.data.write() =
                        FriendsState::Failed(format!("bad friends server URL: {e}"));
                    return;
                }
            }
        }
        let jitter = Duration::from_millis(rand::random::<u64>() % 1000);
        tokio::time::sleep(backoff + jitter).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_reach_no_server_without_a_url() {
        // SAFETY: tests in this crate don't read this variable concurrently.
        unsafe { std::env::remove_var("ETERNAL_FRIENDS_URL") };
        assert_eq!(service_url(), None);
    }

    #[test]
    fn presence_words_become_activities_and_back() {
        assert_eq!(activity_for("ONLINE"), Some(Activity::Menus));
        assert_eq!(
            activity_for("PLAYING_OFFLINE"),
            Some(Activity::Singleplayer)
        );
        let mp = activity_for("PLAYING_SERVER");
        assert!(matches!(
            mp,
            Some(Activity::Multiplayer {
                joinable: false,
                ..
            })
        ));
        assert_eq!(status_of(Status::Online, &mp), FriendStatus::PlayingServer);
        assert_eq!(status_of(Status::Offline, &mp), FriendStatus::Offline);
        assert_eq!(status_of(Status::Online, &None), FriendStatus::Online);
    }

    #[test]
    fn a_snapshot_fills_the_lists_and_presence_updates_them() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let shared = FriendsShared::default();
        let id = "11111111-1111-1111-1111-111111111111";
        apply(
            &shared,
            &rt,
            ServerMessage::Snapshot {
                friends: vec![Friend {
                    uuid: id.into(),
                    username: "Alice".into(),
                    status: Status::Offline,
                    activity: None,
                }],
                incoming: vec![Player {
                    uuid: "22222222-2222-2222-2222-222222222222".into(),
                    username: "Bob".into(),
                }],
                outgoing: vec![],
                blocked: vec![],
            },
        );
        apply(
            &shared,
            &rt,
            ServerMessage::PresenceUpdate {
                uuid: id.into(),
                status: Status::Online,
                activity: Some(Activity::Singleplayer),
            },
        );
        let FriendsState::Loaded(lists) = &*shared.data.read() else {
            panic!("not loaded")
        };
        assert_eq!(lists.friends[0].uuid, "11111111111111111111111111111111");
        assert_eq!(lists.friends[0].status, FriendStatus::PlayingOffline);
        assert_eq!(lists.incoming[0].name, "Bob");
    }
}
