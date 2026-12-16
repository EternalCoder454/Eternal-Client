//! Eternal: where the Friends screen's lists come from, behind one trait.
//!
//! The screen reads `ui::friends::FriendsState` and asks a
//! [`FriendsProvider`] to change it. Which provider runs is the
//! `friends_backend` option ([`FriendsBackend`]); a provider that isn't
//! selected is never built, so Microsoft's service gets no request unless
//! `mojang` is chosen. Eternal Friends (`docs/eternal/FRIENDS_PLAN.md`) is
//! the planned default once its server runs; until then the default stays
//! Microsoft's, as vanilla, and choosing it makes no request unless
//! `ETERNAL_FRIENDS_URL` names a server (`eternal::service_url`).

pub mod eternal;
pub mod mojang;

// Eternal: made-up friends for the in-game tests, which play signed out.
#[cfg(feature = "test-harness")]
pub mod fake_lists;

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::ui::friends::{ActionError, FaceCache, FriendsData, FriendsState};

/// Which friends service the Friends screen and presence use
/// (`friends_backend` in `options.json`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FriendsBackend {
    /// No friends service: no requests, no presence.
    Disabled,
    /// Microsoft's (`api.minecraftservices.com`), as vanilla.
    #[default]
    Mojang,
    /// Eternal Friends (`friends.eterneon.net`); not live yet, so it acts as
    /// `Disabled` and says so.
    Eternal,
}

/// The screen's shared state a provider fills in.
#[derive(Clone, Default)]
pub struct FriendsShared {
    pub data: FriendsData,
    pub faces: FaceCache,
    pub error: ActionError,
}

/// A friends service. Calls return at once; results land in
/// [`FriendsShared`].
pub trait FriendsProvider: Send + Sync {
    /// The backend's `options.json` name.
    fn id(&self) -> &'static str;

    /// Reads the lists and presence again.
    fn refresh(&self);

    /// Tells the service our status word (vanilla's presence statuses), when
    /// it changed or is due again (`online::PresencePoster`).
    fn post_status(&self, status: &'static str);

    fn send_request(&self, username: String);
    fn accept_request(&self, uuid: String);
    fn decline_request(&self, uuid: String);
    fn cancel_request(&self, uuid: String);
    fn remove_friend(&self, uuid: String);
}

/// The provider for `backend`, the account's access token (`None` signed
/// out), its undashed uuid and name, and the screen's state.
pub fn provider_for(
    backend: FriendsBackend,
    token: Option<&str>,
    profile: Option<(&str, &str)>,
    rt: &Arc<tokio::runtime::Runtime>,
    shared: &FriendsShared,
) -> Option<Box<dyn FriendsProvider>> {
    if backend != FriendsBackend::Eternal || token.is_none() {
        eternal::stop();
    }
    let token = token?;
    #[cfg(feature = "test-harness")]
    if let Some(kind) = fake_lists::kind(token) {
        return Some(Box::new(FakeProvider {
            kind: kind.to_owned(),
            shared: shared.clone(),
        }));
    }
    Some(match backend {
        FriendsBackend::Mojang => Box::new(mojang::MojangProvider::new(
            Arc::clone(rt),
            token.to_owned(),
            shared.clone(),
        )),
        FriendsBackend::Disabled => Box::new(Unavailable {
            id: "disabled",
            message: "Friends are turned off",
            shared: shared.clone(),
        }),
        FriendsBackend::Eternal => match (eternal::service_url(), profile) {
            (Some(url), Some((uuid, username))) => Box::new(eternal::EternalProvider::new(
                Arc::clone(rt),
                url,
                eternal::Account {
                    access_token: token.to_owned(),
                    uuid: uuid.to_owned(),
                    username: username.to_owned(),
                },
                shared.clone(),
            )),
            _ => Box::new(Unavailable {
                id: "eternal",
                message: "Eternal Friends isn't available yet",
                shared: shared.clone(),
            }),
        },
    })
}

/// A backend that does nothing over the network and shows why.
struct Unavailable {
    id: &'static str,
    message: &'static str,
    shared: FriendsShared,
}

impl FriendsProvider for Unavailable {
    fn id(&self) -> &'static str {
        self.id
    }

    fn refresh(&self) {
        *self.shared.data.write() = FriendsState::Failed(self.message.into());
    }

    fn post_status(&self, _status: &'static str) {}

    fn send_request(&self, _username: String) {
        self.refuse();
    }

    fn accept_request(&self, _uuid: String) {
        self.refuse();
    }

    fn decline_request(&self, _uuid: String) {
        self.refuse();
    }

    fn cancel_request(&self, _uuid: String) {
        self.refuse();
    }

    fn remove_friend(&self, _uuid: String) {
        self.refuse();
    }
}

impl Unavailable {
    fn refuse(&self) {
        *self.shared.error.write() = Some(self.message.into());
    }
}

/// The in-game tests' made-up lists, changed in place.
#[cfg(feature = "test-harness")]
struct FakeProvider {
    kind: String,
    shared: FriendsShared,
}

#[cfg(feature = "test-harness")]
impl FakeProvider {
    fn apply(&self, action: crate::ui::friends::FriendAction) {
        let mut state = self.shared.data.write();
        if let FriendsState::Loaded(lists) = &mut *state {
            *self.shared.error.write() = fake_lists::apply(lists, &action).err();
        }
    }
}

#[cfg(feature = "test-harness")]
impl FriendsProvider for FakeProvider {
    fn id(&self) -> &'static str {
        "fake"
    }

    fn refresh(&self) {
        *self.shared.data.write() = fake_lists::state(&self.kind);
    }

    fn post_status(&self, _status: &'static str) {}

    fn send_request(&self, username: String) {
        self.apply(crate::ui::friends::FriendAction::AddByName(username));
    }

    fn accept_request(&self, uuid: String) {
        use crate::ui::friends::{FriendAction, UpdateType};
        self.apply(FriendAction::ById(uuid, UpdateType::Add));
    }

    fn decline_request(&self, uuid: String) {
        self.remove_friend(uuid);
    }

    fn cancel_request(&self, uuid: String) {
        self.remove_friend(uuid);
    }

    fn remove_friend(&self, uuid: String) {
        use crate::ui::friends::{FriendAction, UpdateType};
        self.apply(FriendAction::ById(uuid, UpdateType::Remove));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt() -> Arc<tokio::runtime::Runtime> {
        Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap(),
        )
    }

    #[test]
    fn the_backend_is_microsofts_until_eternal_friends_runs() {
        assert_eq!(FriendsBackend::default(), FriendsBackend::Mojang);
        let parsed: FriendsBackend = serde_json::from_str("\"disabled\"").unwrap();
        assert_eq!(parsed, FriendsBackend::Disabled);
    }

    #[test]
    fn signed_out_there_is_no_provider() {
        let shared = FriendsShared::default();
        assert!(provider_for(FriendsBackend::Mojang, None, None, &rt(), &shared).is_none());
    }

    #[test]
    fn off_and_not_yet_live_backends_say_so_without_the_network() {
        for (backend, id) in [
            (FriendsBackend::Disabled, "disabled"),
            (FriendsBackend::Eternal, "eternal"),
        ] {
            let shared = FriendsShared::default();
            let provider = provider_for(
                backend,
                Some("token"),
                Some(("0123", "Tester")),
                &rt(),
                &shared,
            )
            .unwrap();
            assert_eq!(provider.id(), id);
            provider.refresh();
            assert!(matches!(&*shared.data.read(), FriendsState::Failed(_)));
            provider.send_request("Someone".into());
            assert!(shared.error.read().is_some());
        }
    }

    #[test]
    fn mojang_is_built_only_when_chosen() {
        let shared = FriendsShared::default();
        let provider =
            provider_for(FriendsBackend::Mojang, Some("token"), None, &rt(), &shared).unwrap();
        assert_eq!(provider.id(), "mojang");
    }
}
