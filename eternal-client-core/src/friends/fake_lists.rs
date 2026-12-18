//! Eternal: made-up friends lists for the in-game tests, which play as an
//! offline player with no Microsoft account. The harness's `fake_friends`
//! option signs the menu in with a token naming one of [`KINDS`]; the
//! Friends screen then reads and changes these lists in place of the
//! friends service, and nothing goes over the network.

use crate::ui::friends::{
    FriendAction, FriendLists, FriendStatus, FriendView, FriendsState, UpdateType, sort_friends,
};

const TOKEN_PREFIX: &str = "eternal-test-friends:";

/// `populated`: friends in every state, enough to scroll, and requests both
/// ways. `requests`: requests but no friends. `empty`, `loading` and
/// `failed` are the screen's other states.
pub const KINDS: [&str; 5] = ["populated", "requests", "empty", "loading", "failed"];

/// The menu's access token for `kind`.
pub fn token(kind: &str) -> Result<String, String> {
    if KINDS.contains(&kind) {
        Ok(format!("{TOKEN_PREFIX}{kind}"))
    } else {
        Err(format!("fake_friends is one of {}", KINDS.join(", ")))
    }
}

/// The kind a made-up token names, or `None` for a real token.
pub fn kind(token: &str) -> Option<&str> {
    token.strip_prefix(TOKEN_PREFIX)
}

/// What the friends service would have answered for `kind`.
pub fn state(kind: &str) -> FriendsState {
    use FriendStatus::*;
    let friends: &[(&str, FriendStatus)] = &[
        ("Alex_Builds", PlayingServer),
        ("CopperGolem", Online),
        ("TheLongestNameOK", PlayingRealms),
        ("redstone_rae", PlayingOffline),
        ("Sniffer", PlayingHostedServer),
        ("Amethyst", Offline),
        ("bamboo_raft", Offline),
        ("Creeper_Kid", Offline),
        ("Dripstone", Offline),
        ("Elytra4Life", Offline),
        ("Fox_In_Snow", Offline),
        ("Glowberry", Offline),
    ];
    let incoming = ["NewNeighbour", "Pillager_Pal"];
    let outgoing = ["SlowMushroom"];
    let lists = |friends: &[(&str, FriendStatus)]| {
        let mut lists = FriendLists {
            friends: friends
                .iter()
                .map(|(name, status)| view(name, status.clone()))
                .collect(),
            incoming: incoming.iter().map(|name| request(name)).collect(),
            outgoing: outgoing.iter().map(|name| request(name)).collect(),
        };
        sort_friends(&mut lists.friends);
        lists
    };
    match kind {
        "populated" => FriendsState::Loaded(lists(friends)),
        "requests" => FriendsState::Loaded(lists(&[])),
        "loading" => FriendsState::Loading,
        "failed" => FriendsState::Failed("Friends service unavailable, try again later".into()),
        _ => FriendsState::Loaded(FriendLists::default()),
    }
}

/// Does what the friends service would for `action`. The name `Unknown`
/// fails as an unknown player would, to show the screen's error.
pub fn apply(lists: &mut FriendLists, action: &FriendAction) -> Result<(), String> {
    match action {
        FriendAction::AddByName(name) => {
            if name.eq_ignore_ascii_case("unknown") {
                return Err("Unknown player name".into());
            }
            let same = |f: &FriendView| f.name.eq_ignore_ascii_case(name);
            if let Some(i) = lists.incoming.iter().position(same) {
                accept(lists, i);
            } else if !lists.friends.iter().any(same) && !lists.outgoing.iter().any(same) {
                lists.outgoing.push(request(name));
            }
        }
        FriendAction::ById(uuid, UpdateType::Add) => {
            if let Some(i) = lists.incoming.iter().position(|f| &f.uuid == uuid) {
                accept(lists, i);
            }
        }
        FriendAction::ById(uuid, UpdateType::Remove) => {
            for list in [&mut lists.friends, &mut lists.incoming, &mut lists.outgoing] {
                list.retain(|f| &f.uuid != uuid);
            }
        }
    }
    Ok(())
}

fn accept(lists: &mut FriendLists, incoming: usize) {
    let mut friend = lists.incoming.remove(incoming);
    friend.status = FriendStatus::Online;
    lists.friends.push(friend);
    sort_friends(&mut lists.friends);
}

fn view(name: &str, status: FriendStatus) -> FriendView {
    FriendView {
        name: name.into(),
        uuid: uuid_for(name),
        status,
        hosting: None,
    }
}

fn request(name: &str) -> FriendView {
    view(name, FriendStatus::Offline)
}

/// A steady made-up undashed UUID per name, so each gets the same default
/// skin's face every run.
pub(crate) fn uuid_for(name: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut out = String::with_capacity(32);
    for round in 0u8..2 {
        for b in name.bytes().chain([round]) {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        out.push_str(&format!("{hash:016x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(kind: &str) -> FriendLists {
        match state(kind) {
            FriendsState::Loaded(lists) => lists,
            _ => panic!("{kind} isn't loaded"),
        }
    }

    #[test]
    fn a_token_names_its_kind() {
        for kind in KINDS {
            assert_eq!(super::kind(&token(kind).unwrap()), Some(kind));
        }
        assert!(token("nonsense").is_err());
        assert_eq!(super::kind("a-real-token"), None);
    }

    #[test]
    fn made_up_uuids_parse_and_differ() {
        let lists = loaded("populated");
        let mut uuids: Vec<_> = lists.friends.iter().map(|f| f.uuid.clone()).collect();
        for uuid in &uuids {
            assert!(uuid.parse::<uuid::Uuid>().is_ok(), "{uuid}");
        }
        uuids.sort();
        uuids.dedup();
        assert_eq!(uuids.len(), lists.friends.len());
    }

    #[test]
    fn accepting_and_removing_move_people_between_lists() {
        let mut lists = loaded("populated");
        let incoming = lists.incoming[0].clone();
        apply(
            &mut lists,
            &FriendAction::ById(incoming.uuid.clone(), UpdateType::Add),
        )
        .unwrap();
        assert!(lists.friends.iter().any(|f| f.uuid == incoming.uuid));
        assert!(lists.incoming.iter().all(|f| f.uuid != incoming.uuid));

        apply(
            &mut lists,
            &FriendAction::ById(incoming.uuid.clone(), UpdateType::Remove),
        )
        .unwrap();
        assert!(lists.friends.iter().all(|f| f.uuid != incoming.uuid));

        apply(&mut lists, &FriendAction::AddByName("Someone".into())).unwrap();
        assert!(lists.outgoing.iter().any(|f| f.name == "Someone"));
        assert!(apply(&mut lists, &FriendAction::AddByName("unknown".into())).is_err());
    }
}
