//! Microsoft's friends service (`api.minecraftservices.com/friends` and
//! `/presence`), as vanilla 26.4 uses it.
//!
//! Eternal: moved here from `ui/friends.rs` unchanged, behind
//! [`super::FriendsProvider`]; nothing here runs unless the friends backend
//! is `mojang`.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{FriendsProvider, FriendsShared};
use crate::ui::friends::{
    ActionError, FaceCache, FriendAction, FriendLists, FriendStatus, FriendView, FriendsData,
    FriendsState, UpdateType, fetch_face, sort_friends,
};

const FRIENDS_URL: &str = "https://api.minecraftservices.com/friends";
const PRESENCE_URL: &str = "https://api.minecraftservices.com/presence";

#[derive(Deserialize)]
struct Friend {
    #[serde(rename = "profileId")]
    profile_id: String,
    name: String,
}

#[derive(Deserialize, Default)]
struct FriendsList {
    #[serde(default)]
    friends: Vec<Friend>,
    #[serde(default, rename = "incomingRequests")]
    incoming_requests: Vec<Friend>,
    #[serde(default, rename = "outgoingRequests")]
    outgoing_requests: Vec<Friend>,
}

#[derive(Deserialize)]
struct PresenceEntry {
    #[serde(rename = "profileId")]
    profile_id: String,
    status: String,
}

#[derive(Deserialize, Default)]
struct PresenceResponse {
    #[serde(default)]
    presence: Vec<PresenceEntry>,
}

/// Set the shared state to `Loading` and spawn a fetch that resolves it to
/// `Loaded`/`Failed`. Once loaded, spawn a skin fetch per uuid (friends and
/// requests) that fills `faces`. Cheap to call again to refresh.
fn refresh_friends(
    rt: Arc<tokio::runtime::Runtime>,
    access_token: String,
    data: &FriendsData,
    faces: &FaceCache,
) {
    *data.write() = FriendsState::Loading;
    let data = Arc::clone(data);
    let faces = Arc::clone(faces);
    let spawn_rt = Arc::clone(&rt);
    spawn_rt.spawn(async move {
        match fetch(&access_token).await {
            Ok(lists) => {
                let uuids = lists
                    .friends
                    .iter()
                    .chain(&lists.incoming)
                    .chain(&lists.outgoing)
                    .map(|f| f.uuid.clone());
                for uuid in uuids {
                    fetch_face(&rt, uuid, &faces);
                }
                *data.write() = FriendsState::Loaded(lists);
            }
            Err(e) => *data.write() = FriendsState::Failed(e),
        }
    });
}

/// Perform a friend mutation, then re-fetch on success (so presence + new faces
/// update). On failure, write the message into `err`.
fn friend_action(
    rt: Arc<tokio::runtime::Runtime>,
    access_token: String,
    action: FriendAction,
    data: &FriendsData,
    faces: &FaceCache,
    err: &ActionError,
) {
    *err.write() = None;
    let data = Arc::clone(data);
    let faces = Arc::clone(faces);
    let err = Arc::clone(err);
    let spawn_rt = Arc::clone(&rt);
    spawn_rt.spawn(async move {
        let result = match &action {
            FriendAction::AddByName(name) => {
                action_by_name(&access_token, name, UpdateType::Add).await
            }
            FriendAction::ById(uuid, update) => action_by_id(&access_token, uuid, *update).await,
        };
        match result {
            Ok(()) => refresh_friends(rt, access_token, &data, &faces),
            Err(msg) => *err.write() = Some(msg),
        }
    });
}

async fn fetch(access_token: &str) -> Result<FriendLists, String> {
    let list = get_friends(access_token).await?;
    // Presence requires announcing our own status; the API returns friends'
    // presence in the response. A failure here is non-fatal: show everyone
    // offline rather than erroring out.
    let presence = get_presence(access_token).await.unwrap_or_default();

    let mut friends: Vec<FriendView> = list
        .friends
        .into_iter()
        .map(|f| {
            let status = presence
                .get(&f.profile_id)
                .cloned()
                .unwrap_or(FriendStatus::Offline);
            FriendView {
                name: f.name,
                uuid: f.profile_id,
                status,
                hosting: None,
            }
        })
        .collect();
    sort_friends(&mut friends);

    Ok(FriendLists {
        friends,
        incoming: list
            .incoming_requests
            .into_iter()
            .map(request_view)
            .collect(),
        outgoing: list
            .outgoing_requests
            .into_iter()
            .map(request_view)
            .collect(),
    })
}

/// Requests carry no presence; render as offline (status isn't shown for them).
fn request_view(f: Friend) -> FriendView {
    FriendView {
        name: f.name,
        uuid: f.profile_id,
        status: FriendStatus::Offline,
        hosting: None,
    }
}

async fn get_friends(access_token: &str) -> Result<FriendsList, String> {
    let resp = eternal_http::client()
        .get(FRIENDS_URL)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|e| format!("Friends fetch failed: {e}"))?;
    check_status(&resp, false)?;
    resp.json()
        .await
        .map_err(|e| format!("Friends response parse failed: {e}"))
}

/// Posts our presence ("ONLINE", idle) and reads back friends' presence,
/// returned keyed by undashed profile id.
async fn get_presence(access_token: &str) -> Result<HashMap<String, FriendStatus>, String> {
    let resp = eternal_http::client()
        .post(PRESENCE_URL)
        .bearer_auth(access_token)
        // Eternal: what the Visibility option and the activity say.
        .json(&serde_json::json!({ "status": crate::online::posted_status() }))
        .send()
        .await
        .map_err(|e| format!("Presence post failed: {e}"))?;
    check_status(&resp, false)?;
    let parsed: PresenceResponse = resp
        .json()
        .await
        .map_err(|e| format!("Presence parse failed: {e}"))?;
    Ok(parsed
        .presence
        .into_iter()
        .map(|mut e| {
            // /presence returns dashed UUIDs; /friends returns undashed.
            e.profile_id.retain(|c| c != '-');
            (e.profile_id, FriendStatus::from_presence(&e.status))
        })
        .collect())
}

#[derive(Serialize)]
struct FriendActionRequest<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(rename = "profileId", skip_serializing_if = "Option::is_none")]
    profile_id: Option<&'a str>,
    #[serde(rename = "updateType")]
    update_type: &'static str,
}

async fn action_by_id(
    access_token: &str,
    profile_id: &str,
    action: UpdateType,
) -> Result<(), String> {
    put_action(
        access_token,
        FriendActionRequest {
            name: None,
            profile_id: Some(profile_id),
            update_type: action.as_str(),
        },
        false,
    )
    .await
}

async fn action_by_name(access_token: &str, name: &str, action: UpdateType) -> Result<(), String> {
    put_action(
        access_token,
        FriendActionRequest {
            name: Some(name),
            profile_id: None,
            update_type: action.as_str(),
        },
        true,
    )
    .await
}

async fn put_action(
    access_token: &str,
    body: FriendActionRequest<'_>,
    by_name: bool,
) -> Result<(), String> {
    let resp = eternal_http::client()
        .put(FRIENDS_URL)
        .bearer_auth(access_token)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Friend action failed: {e}"))?;
    check_status(&resp, by_name)
}

fn check_status(resp: &reqwest::Response, by_name: bool) -> Result<(), String> {
    let status = resp.status();
    if status.is_success() {
        return Ok(());
    }
    Err(match status.as_u16() {
        400 if by_name => "Unknown player name".to_string(),
        401 => "Session expired — sign in again".to_string(),
        403 => "Account has no active Java profile".to_string(),
        429 => "Rate limited — try again shortly".to_string(),
        s if s >= 500 => "Friends service unavailable, try again later".to_string(),
        s => format!("Friends service returned HTTP {s}"),
    })
}

/// Eternal: posts our presence on its own, without reading the friends back.
fn post_presence(rt: &tokio::runtime::Runtime, access_token: String, status: &'static str) {
    rt.spawn(async move {
        let result = eternal_http::client()
            .post(PRESENCE_URL)
            .bearer_auth(access_token)
            .json(&serde_json::json!({ "status": status }))
            .send()
            .await;
        if let Err(error) = result {
            tracing::debug!("Presence post failed: {error}");
        }
    });
}

/// Microsoft's friends, for the signed-in account's access token.
pub struct MojangProvider {
    rt: Arc<tokio::runtime::Runtime>,
    token: String,
    shared: FriendsShared,
}

impl MojangProvider {
    pub fn new(rt: Arc<tokio::runtime::Runtime>, token: String, shared: FriendsShared) -> Self {
        Self { rt, token, shared }
    }

    fn act(&self, action: FriendAction) {
        friend_action(
            Arc::clone(&self.rt),
            self.token.clone(),
            action,
            &self.shared.data,
            &self.shared.faces,
            &self.shared.error,
        );
    }
}

impl FriendsProvider for MojangProvider {
    fn id(&self) -> &'static str {
        "mojang"
    }

    fn refresh(&self) {
        refresh_friends(
            Arc::clone(&self.rt),
            self.token.clone(),
            &self.shared.data,
            &self.shared.faces,
        );
    }

    fn post_status(&self, status: &'static str) {
        post_presence(&self.rt, self.token.clone(), status);
    }

    fn send_request(&self, username: String) {
        self.act(FriendAction::AddByName(username));
    }

    // Microsoft's API has one call for accepting and adding, and one for
    // declining, cancelling and removing.
    fn accept_request(&self, uuid: String) {
        self.act(FriendAction::ById(uuid, UpdateType::Add));
    }

    fn decline_request(&self, uuid: String) {
        self.act(FriendAction::ById(uuid, UpdateType::Remove));
    }

    fn cancel_request(&self, uuid: String) {
        self.act(FriendAction::ById(uuid, UpdateType::Remove));
    }

    fn remove_friend(&self, uuid: String) {
        self.act(FriendAction::ById(uuid, UpdateType::Remove));
    }
}
