//! Eternal: vanilla's Social Interactions screen, the logic behind it: who is
//! hidden, which players each tab lists, and the search over them.
//!
//! Vanilla's `PlayerSocialManager` keeps the hidden players in memory only,
//! for as long as the game runs (a disconnect keeps them), and drops the chat
//! of a hidden sender (`shouldHideMessageFrom`). This does the same. The
//! Blocked tab would list the Microsoft account's block list; the client has no
//! access to it (and calls no account API from here), so that tab is always
//! empty. There is no Report button: reporting needs Mojang's services.
//!
//! The drawing is `ui/menu/social_screen.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use eternal_game::player::tab_list::TabList;
use uuid::Uuid;

/// The screen's tabs, in vanilla's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocialTab {
    All,
    Hidden,
    Blocked,
}

impl SocialTab {
    pub const ALL: [Self; 3] = [Self::All, Self::Hidden, Self::Blocked];

    /// `gui.socialInteractions.tab_*`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Hidden => "Hidden",
            Self::Blocked => "Blocked",
        }
    }
}

/// A player on the server, as the screen shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocialPlayer {
    pub uuid: Uuid,
    pub name: String,
}

/// The players hidden this session, and the names they had when last seen
/// (a hidden player who left is still listed under Hidden).
#[derive(Debug, Default)]
pub struct HiddenPlayers {
    hidden: HashSet<Uuid>,
    names: HashMap<Uuid, String>,
}

impl HiddenPlayers {
    /// `PlayerSocialManager.hidePlayer`.
    pub fn hide(&mut self, uuid: Uuid, name: &str) {
        self.hidden.insert(uuid);
        self.names.insert(uuid, name.to_owned());
    }

    /// `PlayerSocialManager.showPlayer`.
    pub fn show(&mut self, uuid: Uuid) {
        self.hidden.remove(&uuid);
    }

    #[must_use]
    pub fn is_hidden(&self, uuid: &Uuid) -> bool {
        self.hidden.contains(uuid)
    }

    /// Remembers who `uuid` is, for the Hidden tab once they leave.
    pub fn note_name(&mut self, uuid: Uuid, name: &str) {
        if self.hidden.contains(&uuid) {
            self.names.insert(uuid, name.to_owned());
        }
    }

    /// Whether a chat message from `sender` is dropped: the sender is hidden
    /// and is not you (`ChatListener` never hides your own messages).
    #[must_use]
    pub fn hides_message(&self, sender: Option<Uuid>, own: Uuid) -> bool {
        sender.is_some_and(|sender| sender != own && self.hidden.contains(&sender))
    }

    /// A hidden player's remembered name.
    fn name_of(&self, uuid: &Uuid) -> String {
        self.names
            .get(uuid)
            .cloned()
            .unwrap_or_else(|| uuid.to_string())
    }
}

static HIDDEN: Mutex<Option<HiddenPlayers>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut HiddenPlayers) -> R) -> R {
    let mut guard = HIDDEN.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HiddenPlayers::default))
}

/// Whether a chat message from `sender` is dropped for being hidden.
#[must_use]
pub fn hides_message(sender: Option<Uuid>, own: Uuid) -> bool {
    with(|hidden| hidden.hides_message(sender, own))
}

#[must_use]
pub fn is_hidden(uuid: &Uuid) -> bool {
    with(|hidden| hidden.is_hidden(uuid))
}

/// Flips `player`'s hidden state; true when they are hidden now.
pub fn toggle(player: &SocialPlayer) -> bool {
    with(|hidden| {
        if hidden.is_hidden(&player.uuid) {
            hidden.show(player.uuid);
            false
        } else {
            hidden.hide(player.uuid, &player.name);
            true
        }
    })
}

/// The hidden players as the Hidden tab lists them, `online` being who is on
/// the server now.
#[must_use]
pub fn hidden_players(online: &[SocialPlayer]) -> Vec<SocialPlayer> {
    with(|hidden| {
        for player in online {
            hidden.note_name(player.uuid, &player.name);
        }
        hidden_from(hidden, online)
    })
}

fn hidden_from(hidden: &HiddenPlayers, online: &[SocialPlayer]) -> Vec<SocialPlayer> {
    let mut players: Vec<SocialPlayer> = hidden
        .hidden
        .iter()
        .map(|uuid| SocialPlayer {
            uuid: *uuid,
            name: online
                .iter()
                .find(|p| p.uuid == *uuid)
                .map_or_else(|| hidden.name_of(uuid), |p| p.name.clone()),
        })
        .collect();
    sort_by_name(&mut players);
    players
}

static FAKE_PLAYERS: AtomicU8 = AtomicU8::new(0);

/// Test harness only: that many made-up players join the tab list's.
pub fn set_fake_players(count: u8) {
    FAKE_PLAYERS.store(count, Ordering::Relaxed);
}

/// The players on the server, listed in the tab list.
#[must_use]
pub fn online_players(tab_list: &TabList) -> Vec<SocialPlayer> {
    let mut players: Vec<SocialPlayer> = tab_list
        .players
        .values()
        .filter(|p| p.listed)
        .map(|p| SocialPlayer {
            uuid: p.uuid,
            name: p.name.clone(),
        })
        .collect();
    for n in 0..FAKE_PLAYERS.load(Ordering::Relaxed) {
        players.push(SocialPlayer {
            uuid: Uuid::from_u128(0xFA4E_0000 + u128::from(n)),
            name: format!("Fake{}", n + 1),
        });
    }
    sort_by_name(&mut players);
    players
}

fn sort_by_name(players: &mut [SocialPlayer]) {
    players.sort_by_cached_key(|p| (p.name.to_lowercase(), p.uuid));
}

/// The players a tab lists once `query` is applied.
#[must_use]
pub fn tab_players(tab: SocialTab, online: &[SocialPlayer], query: &str) -> Vec<SocialPlayer> {
    let list = match tab {
        SocialTab::All => online.to_vec(),
        SocialTab::Hidden => hidden_players(online),
        // The Microsoft block list is not reachable from here.
        SocialTab::Blocked => Vec::new(),
    };
    filter(list, query)
}

/// `players` whose names hold `query`, ignoring case and surrounding blanks.
#[must_use]
pub fn filter(players: Vec<SocialPlayer>, query: &str) -> Vec<SocialPlayer> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return players;
    }
    players
        .into_iter()
        .filter(|p| p.name.to_lowercase().contains(&query))
        .collect()
}

static OPEN_REQUEST: AtomicBool = AtomicBool::new(false);

/// The Social Interactions key was pressed in game.
pub fn request_open() {
    OPEN_REQUEST.store(true, Ordering::Relaxed);
}

#[must_use]
pub fn take_open_request() -> bool {
    OPEN_REQUEST.swap(false, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(n: u128, name: &str) -> SocialPlayer {
        SocialPlayer {
            uuid: Uuid::from_u128(n),
            name: name.into(),
        }
    }

    #[test]
    fn a_hidden_sender_is_dropped_but_never_you() {
        let me = Uuid::from_u128(1);
        let other = Uuid::from_u128(2);
        let stranger = Uuid::from_u128(3);
        let mut hidden = HiddenPlayers::default();
        hidden.hide(other, "Other");
        hidden.hide(me, "Me");
        assert!(hidden.hides_message(Some(other), me));
        assert!(!hidden.hides_message(Some(stranger), me));
        // Your own lines always show, and system messages have no sender.
        assert!(!hidden.hides_message(Some(me), me));
        assert!(!hidden.hides_message(None, me));
        hidden.show(other);
        assert!(!hidden.hides_message(Some(other), me));
    }

    #[test]
    fn hidden_players_keep_their_names_after_leaving() {
        let mut hidden = HiddenPlayers::default();
        let alex = player(5, "Alex");
        hidden.hide(alex.uuid, &alex.name);
        // Nobody online: still listed, under the name they had.
        assert_eq!(hidden_from(&hidden, &[]), std::slice::from_ref(&alex));
        // A rename shows the name on the server now.
        let renamed = player(5, "Alexa");
        assert_eq!(
            hidden_from(&hidden, std::slice::from_ref(&renamed)),
            [renamed]
        );
        hidden.show(alex.uuid);
        assert!(hidden_from(&hidden, &[]).is_empty());
    }

    #[test]
    fn search_ignores_case_and_blanks() {
        let list = vec![
            player(1, "Alex"),
            player(2, "alexandra"),
            player(3, "Steve"),
        ];
        let names = |q: &str| -> Vec<String> {
            filter(list.clone(), q)
                .into_iter()
                .map(|p| p.name)
                .collect()
        };
        assert_eq!(names("ALEX"), ["Alex", "alexandra"]);
        assert_eq!(names("  "), ["Alex", "alexandra", "Steve"]);
        assert_eq!(names(" eve "), ["Steve"]);
        assert!(names("zzz").is_empty());
    }

    #[test]
    fn tabs_list_who_they_should() {
        let online = vec![player(0xA001, "Zed"), player(0xA002, "amy")];
        assert_eq!(tab_players(SocialTab::All, &online, ""), online_sorted());
        assert_eq!(tab_players(SocialTab::All, &online, "z").len(), 1);
        // No block-list access: always empty.
        assert!(tab_players(SocialTab::Blocked, &online, "").is_empty());

        fn online_sorted() -> Vec<SocialPlayer> {
            // The tab keeps the order it was given (already sorted by the
            // caller).
            vec![player(0xA001, "Zed"), player(0xA002, "amy")]
        }
    }

    #[test]
    fn the_global_toggle_hides_and_shows() {
        let alex = player(0xB0B0_0001, "Alex");
        assert!(!is_hidden(&alex.uuid));
        assert!(toggle(&alex));
        assert!(is_hidden(&alex.uuid));
        assert!(hides_message(Some(alex.uuid), Uuid::from_u128(9)));
        assert!(
            tab_players(SocialTab::Hidden, &[], "alex")
                .iter()
                .any(|p| p.uuid == alex.uuid)
        );
        assert!(!toggle(&alex));
        assert!(!hides_message(Some(alex.uuid), Uuid::from_u128(9)));
    }

    #[test]
    fn listed_players_sort_by_name() {
        let mut list = vec![player(2, "bob"), player(1, "Alice"), player(3, "Carl")];
        sort_by_name(&mut list);
        let names: Vec<_> = list.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Alice", "bob", "Carl"]);
    }
}
