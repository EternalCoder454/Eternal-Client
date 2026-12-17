//! What the Friends screen shows: the lists, each friend's status and face.
//!
//! Eternal: the services that fill these (Microsoft's, Eternal Friends, the
//! tests' made-up lists) are providers in `crate::friends`.

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::RwLock;

/// A friend's online status, resolved from the presence response. Mirrors the
/// vanilla `gui.friends.presence.status.*` states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FriendStatus {
    Offline,
    Online,
    PlayingOffline,
    PlayingServer,
    // Eternal: what the presence says they're playing, where it says more
    // than "a server".
    PlayingHostedServer,
    PlayingRealms,
}

impl FriendStatus {
    pub fn is_online(&self) -> bool {
        !matches!(self, Self::Offline)
    }

    /// Eternal: the presence API's status string.
    pub fn from_presence(status: &str) -> Self {
        match status {
            "ONLINE" => Self::Online,
            "PLAYING_OFFLINE" => Self::PlayingOffline,
            "PLAYING_HOSTED_SERVER" => Self::PlayingHostedServer,
            "PLAYING_REALMS" => Self::PlayingRealms,
            // PLAYING_SERVER, and any other PLAYING_* the API adds.
            s if s.starts_with("PLAYING") => Self::PlayingServer,
            _ => Self::Offline,
        }
    }
}

/// A list entry ready to display: name, UUID (for the skin face) and presence
/// (only meaningful/rendered for confirmed friends, not requests).
#[derive(Clone, Debug)]
pub struct FriendView {
    pub name: String,
    pub uuid: String,
    pub status: FriendStatus,
    /// Eternal: the world they share with friends (Eternal Friends only).
    pub hosting: Option<HostedRoom>,
}

/// Eternal: a friend's shared singleplayer world (`friends::sharing`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostedRoom {
    pub room_id: String,
    pub world_name: String,
    pub players: u8,
    pub max_players: u8,
}

/// The three friends lists, ready to render.
#[derive(Clone, Default)]
pub struct FriendLists {
    pub friends: Vec<FriendView>,
    pub incoming: Vec<FriendView>,
    pub outgoing: Vec<FriendView>,
}

/// Shared cache of fetched 8x8 faces, keyed by undashed UUID. Mirrors the
/// `PingResults` favicon pattern; uploaded to the renderer face atlas.
pub type FaceCache = Arc<RwLock<HashMap<String, Vec<u8>>>>;

/// Last friend-mutation error, shown inline on the screen (vanilla uses
/// toasts).
pub type ActionError = Arc<RwLock<Option<String>>>;

#[derive(Clone, Default)]
pub enum FriendsState {
    /// Never fetched (or no signed-in account).
    #[default]
    Idle,
    Loading,
    Loaded(FriendLists),
    Failed(String),
}

pub type FriendsData = Arc<RwLock<FriendsState>>;

#[derive(Clone, Copy)]
pub enum UpdateType {
    Add,
    Remove,
}

impl UpdateType {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Add => "ADD",
            Self::Remove => "REMOVE",
        }
    }
}

/// A friend mutation requested by the UI.
pub enum FriendAction {
    AddByName(String),
    ById(String, UpdateType),
}

/// Fetches `uuid`'s 8x8 face into `faces` unless it's there already.
pub fn fetch_face(rt: &tokio::runtime::Runtime, uuid: String, faces: &FaceCache) {
    if uuid.is_empty() || faces.read().contains_key(&uuid) {
        return;
    }
    let faces = Arc::clone(faces);
    rt.spawn(async move {
        if let Ok(skin) = eternal_game::player::skin::fetch_skin_texture(&uuid).await
            && let Some(face) = eternal_render::renderer::pipelines::menu_overlay::extract_face_8x8(
                &skin.pixels,
                skin.width,
                skin.height,
            )
        {
            faces.write().insert(uuid, face);
        }
    });
}

/// Online first, then alphabetical.
pub fn sort_friends(friends: &mut [FriendView]) {
    friends.sort_by(|a, b| {
        b.status
            .is_online()
            .cmp(&a.status.is_online())
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_statuses_say_what_a_friend_is_playing() {
        assert_eq!(FriendStatus::from_presence("ONLINE"), FriendStatus::Online);
        assert_eq!(
            FriendStatus::from_presence("PLAYING_REALMS"),
            FriendStatus::PlayingRealms
        );
        assert_eq!(
            FriendStatus::from_presence("PLAYING_HOSTED_SERVER"),
            FriendStatus::PlayingHostedServer
        );
        assert_eq!(
            FriendStatus::from_presence("PLAYING_SOMETHING_NEW"),
            FriendStatus::PlayingServer
        );
        assert_eq!(FriendStatus::from_presence("AWAY"), FriendStatus::Offline);
    }

    #[test]
    fn friends_sort_online_first_then_by_name() {
        let view = |name: &str, status| FriendView {
            name: name.into(),
            uuid: String::new(),
            status,
            hosting: None,
        };
        let mut friends = vec![
            view("zed", FriendStatus::Offline),
            view("Bob", FriendStatus::PlayingRealms),
            view("alice", FriendStatus::Offline),
            view("carl", FriendStatus::Online),
        ];
        sort_friends(&mut friends);
        let names: Vec<_> = friends.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Bob", "carl", "alice", "zed"]);
    }
}
