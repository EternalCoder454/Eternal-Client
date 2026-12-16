//! Eternal: per-server protocol preferences, learned from the server's own
//! complaint.
//!
//! The client pings a server as the native version and adopts the answer
//! (see `resolve::status_protocol`). A multi-version proxy echoes that
//! protocol, but a backend behind it may want another one, and says so
//! as a system chat line ("Unable to connect to Hadeon: Incompatible client!
//! Please use 26.4") or as a kick reason ("Incompatible client! Please use
//! 1.7.2-26.3"). [`observe`] reads such a message; if it names a joinable
//! protocol other than the session's, that protocol is remembered for the
//! server (`server_protocols.json` in the game directory) and the app
//! rejoins once with it ([`take_rejoin`]). Joining uses the preference as
//! the wire protocol without probing ([`preferred`]); a later message
//! asking for another version overwrites it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pomme_protocol::ProtocolVersion;

/// Automatic rejoins closer together than this are a loop, not a fix.
const REJOIN_COOLDOWN: Duration = Duration::from_secs(60);

// ---- parsing ----

/// `text` without `§x` formatting codes, lowercased.
fn plain_lower(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// The protocol a version token names: `26.4`, `26.3.1`, `1.7.2-26.3` (the
/// range's upper end), `1.21.x`.
fn token_protocol(token: &str) -> Option<i32> {
    let token = token.trim_matches(|c: char| matches!(c, '.' | ',' | ';' | '!' | ')' | '(' | '"'));
    let upper = token.rsplit('-').next()?;
    let mut parts: Vec<&str> = upper.split('.').collect();
    while parts.last().is_some_and(|p| p.parse::<u32>().is_err()) {
        parts.pop();
    }
    while parts.len() >= 2 {
        if let Some(v) = ProtocolVersion::from_name(&parts.join(".")) {
            return Some(v.protocol);
        }
        parts.pop();
    }
    None
}

/// The newest protocol among the versions listed after `please use`.
fn versions_after(rest: &str) -> Option<i32> {
    let mut best: Option<i32> = None;
    let mut collected = false;
    for token in rest.split(|c: char| c.is_whitespace() || matches!(c, ',' | '/' | '|')) {
        if token.is_empty() {
            continue;
        }
        if token.starts_with(|c: char| c.is_ascii_digit()) {
            collected = true;
            if let Some(p) = token_protocol(token) {
                best = best.max(Some(p));
            }
        } else if (collected && matches!(token, "or" | "and" | "to"))
            || (!collected
                && matches!(
                    token,
                    "version" | "versions" | "minecraft" | "mc" | "between"
                ))
        {
            // Filler between versions.
        } else {
            break;
        }
    }
    best
}

/// The protocol a "wrong version" message asks for: `(incompatible|outdated)
/// (client|server)` ... `please use <versions>` (a bare `please use <version>`
/// counts when the line is short), colour codes ignored. A range yields its
/// upper end, a list its highest.
pub fn required_protocol(text: &str) -> Option<i32> {
    let t = plain_lower(text);
    for lead in ["incompatible", "outdated"] {
        let mut from = 0;
        while let Some(i) = t[from..].find(lead) {
            let after = from + i + lead.len();
            from = after;
            let rest = t[after..].trim_start();
            let rest = rest
                .strip_prefix("client")
                .or_else(|| rest.strip_prefix("server"));
            if let Some(rest) = rest
                && let Some(j) = rest.find("please use")
                && let Some(p) = versions_after(&rest[j + "please use".len()..])
            {
                return Some(p);
            }
        }
    }
    let trimmed = t.trim();
    if trimmed.len() <= 80
        && let Some(j) = trimmed.find("please use")
    {
        // The versions must come first: "please use /spawn" names none.
        let rest = &trimmed[j + "please use".len()..];
        if rest.trim_start().starts_with(|c: char| c.is_ascii_digit()) {
            return versions_after(rest);
        }
    }
    None
}

// ---- the store ----

/// The protocol each server asked for, by normalised address.
#[derive(Default, Debug, PartialEq)]
pub struct Preferences {
    map: HashMap<String, i32>,
}

impl Preferences {
    pub fn from_json(json: &str) -> Self {
        Self {
            map: serde_json::from_str(json).unwrap_or_default(),
        }
    }

    pub fn to_json(&self) -> String {
        // A sorted map keeps the file stable between saves.
        let sorted: std::collections::BTreeMap<_, _> = self.map.iter().collect();
        serde_json::to_string_pretty(&sorted).unwrap_or_else(|_| "{}".into())
    }

    pub fn get(&self, key: &str) -> Option<i32> {
        self.map.get(key).copied()
    }

    /// Whether this changed anything.
    pub fn set(&mut self, key: &str, protocol: i32) -> bool {
        self.map.insert(key.to_owned(), protocol) != Some(protocol)
    }
}

/// `host:port`, lowercase, the default port spelled out.
pub fn normalise(address: &str) -> String {
    match super::address::ServerAddr::parse(address.trim()) {
        Some(a) => format!("{}:{}", a.host.to_ascii_lowercase(), a.port),
        None => address.trim().to_ascii_lowercase(),
    }
}

// ---- the loop guard ----

/// Allows an automatic rejoin unless one ran moments ago; a join the player
/// made starts it afresh.
#[derive(Default, Debug)]
pub struct RejoinGuard {
    last: Option<Instant>,
}

impl RejoinGuard {
    pub fn allows(&self, now: Instant) -> bool {
        self.last
            .is_none_or(|t| now.duration_since(t) > REJOIN_COOLDOWN)
    }

    pub fn used(&mut self, now: Instant) {
        self.last = Some(now);
    }

    pub fn reset(&mut self) {
        self.last = None;
    }
}

// ---- the session's state ----

/// What [`take_rejoin`] hands the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejoin {
    pub address: String,
    pub protocol: i32,
}

#[derive(Default)]
struct State {
    prefs: Preferences,
    path: Option<PathBuf>,
    /// The address the player joined, and the one now connected to (they
    /// differ after a transfer).
    origin: String,
    current: String,
    guard: RejoinGuard,
    /// An automatic rejoin is under way; its join keeps the guard.
    rejoining: bool,
    pending: Option<Rejoin>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(State::default))
}

/// Loads the preferences from `game_dir`.
pub fn init(game_dir: &std::path::Path) {
    let path = game_dir.join("server_protocols.json");
    let prefs = std::fs::read_to_string(&path)
        .map(|s| Preferences::from_json(&s))
        .unwrap_or_default();
    with(|s| {
        s.prefs = prefs;
        s.path = Some(path);
    });
}

fn save(s: &State) {
    if let Some(path) = &s.path {
        eternal_client_services::disk_writer::write(
            path.clone(),
            s.prefs.to_json().into_bytes(),
            "server protocols",
        );
    }
}

/// A join to `address` starts (from the connection task).
pub fn begin_join(address: &str, transferred: bool) {
    with(|s| {
        let address = normalise(address);
        if !transferred {
            s.origin = address.clone();
        }
        s.current = address;
        // The player's own join starts the guard over; an automatic
        // rejoin and a transfer's join keep it.
        if !std::mem::take(&mut s.rejoining) && !transferred {
            s.guard.reset();
        }
        s.pending = None;
    });
}

/// The protocol remembered for `address`, if it can still be joined.
pub fn preferred(address: &str) -> Option<i32> {
    with(|s| s.prefs.get(&normalise(address))).filter(|p| super::translate::joinable(*p))
}

/// Reads a server message (system chat or a disconnect reason). Records a
/// preference and queues one rejoin when it asks for a joinable protocol
/// other than the session's.
pub fn observe(text: &str) {
    let Some(protocol) = required_protocol(text) else {
        return;
    };
    if !super::translate::joinable(protocol)
        || protocol == eternal_core::version::session_protocol()
    {
        return;
    }
    with(|s| {
        if s.current.is_empty() {
            return;
        }
        let mut changed = s.prefs.set(&s.current.clone(), protocol);
        if s.origin != s.current && !s.origin.is_empty() {
            changed |= s.prefs.set(&s.origin.clone(), protocol);
        }
        if changed {
            save(s);
        }
        let now = Instant::now();
        if s.guard.allows(now) {
            s.guard.used(now);
            s.pending = Some(Rejoin {
                address: s.current.clone(),
                protocol,
            });
        } else {
            tracing::info!("Server asked for protocol {protocol} again; not rejoining");
        }
    });
}

/// Whether a rejoin is waiting.
pub fn rejoin_pending() -> bool {
    with(|s| s.pending.is_some())
}

/// The rejoin to make now, once. Its join is marked automatic.
pub fn take_rejoin() -> Option<Rejoin> {
    with(|s| {
        let r = s.pending.take()?;
        s.rejoining = true;
        Some(r)
    })
}

/// The chat line to show for the rejoin waiting, if one is.
pub fn rejoin_notice() -> Option<String> {
    let protocol = with(|s| s.pending.as_ref().map(|r| r.protocol))?;
    let name = ProtocolVersion::from_protocol(protocol)
        .map(|v| v.name.to_owned())
        .unwrap_or_else(|| protocol.to_string());
    Some(format!("Rejoining as {name} for this server…"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> Option<i32> {
        required_protocol(text)
    }

    #[test]
    fn parses_the_known_forms() {
        assert_eq!(
            p("Unable to connect to Hadeon: Incompatible client! Please use 26.4"),
            Some(778)
        );
        assert_eq!(p("Outdated client! Please use 26.4"), Some(778));
        assert_eq!(p("Incompatible client! Please use 1.7.2-26.3"), Some(777));
        assert_eq!(p("Please use 1.21.4"), Some(769));
        assert_eq!(p("Outdated server! Please use 1.21.4"), Some(769));
        assert_eq!(p("INCOMPATIBLE   CLIENT, please use 26.3."), Some(777));
    }

    #[test]
    fn a_list_takes_the_highest_and_a_range_its_upper_end() {
        assert_eq!(
            p("Incompatible client! Please use 1.21.4, 26.3, 1.21.11"),
            Some(777)
        );
        assert_eq!(
            p("Incompatible client! Please use 1.21.4 or 26.4"),
            Some(778)
        );
        assert_eq!(p("Incompatible client! Please use 1.8-1.21.4"), Some(769));
        assert_eq!(p("Incompatible client! Please use 26.4.x"), Some(778));
        assert_eq!(p("Incompatible client! Please use 26.3.1"), Some(777));
    }

    #[test]
    fn colour_codes_and_components_are_ignored() {
        assert_eq!(p("§cIncompatible client! §ePlease use §f26.4"), Some(778));
        assert_eq!(
            p("§c§lOutdated §rclient! Please use §a1.7.2-26.3§r"),
            Some(777)
        );
        // What a component's plain text gives.
        use eternal_input::chat_component::{Component, ComponentText};
        let component = Component::from_value(&serde_json::json!({
            "text": "Unable to connect to Hadeon: ", "color": "red",
            "extra": [{"text": "Incompatible client! ", "bold": true},
                      {"text": "Please use ", "color": "yellow"},
                      {"text": "26.4", "color": "green"}]
        }))
        .unwrap();
        assert_eq!(p(&component.plain_text()), Some(778));
    }

    #[test]
    fn unrelated_text_names_nothing() {
        assert_eq!(p("Please use /spawn"), None);
        assert_eq!(p("Incompatible client!"), None);
        assert_eq!(p("Please use 1.8"), None);
        assert_eq!(p("hello 26.4"), None);
        let long = format!("{} please use 26.4", "x".repeat(100));
        assert_eq!(p(&long), None);
    }

    #[test]
    fn preferences_round_trip() {
        let mut prefs = Preferences::default();
        assert!(prefs.set("a.example:25565", 778));
        assert!(!prefs.set("a.example:25565", 778));
        assert!(prefs.set("a.example:25565", 777));
        prefs.set("b.example:1", 778);
        let back = Preferences::from_json(&prefs.to_json());
        assert_eq!(back, prefs);
        assert_eq!(back.get("a.example:25565"), Some(777));
        assert_eq!(Preferences::from_json("not json"), Preferences::default());
    }

    #[test]
    fn addresses_are_normalised() {
        assert_eq!(normalise("Play.Example.COM"), "play.example.com:25565");
        assert_eq!(
            normalise("play.example.com:25565"),
            "play.example.com:25565"
        );
        assert_eq!(normalise("host:1234"), "host:1234");
    }

    #[test]
    fn the_guard_allows_one_rejoin_per_join() {
        let mut g = RejoinGuard::default();
        let t = Instant::now();
        assert!(g.allows(t));
        g.used(t);
        assert!(!g.allows(t + Duration::from_secs(5)));
        assert!(g.allows(t + REJOIN_COOLDOWN + Duration::from_secs(1)));
        g.reset();
        assert!(g.allows(t + Duration::from_secs(5)));
    }

    #[test]
    fn observe_records_rejoins_once_and_a_player_join_resets() {
        let _session = eternal_core::version::session_test_lock();
        let dir = std::env::temp_dir().join(format!("eternal-protohint-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        init(&dir);
        let native = pomme_protocol::version::NATIVE.protocol;
        eternal_core::version::set_session_protocol(native);

        begin_join("Hub.Example", false);
        observe("Incompatible client! Please use 1.7.2-26.3");
        assert_eq!(preferred("hub.example"), Some(777));
        assert!(rejoin_pending());
        // The persisted file has it.
        let saved = std::fs::read_to_string(dir.join("server_protocols.json")).unwrap();
        assert!(saved.contains("hub.example:25565"), "{saved}");

        let r = take_rejoin().unwrap();
        assert_eq!(
            r,
            Rejoin {
                address: "hub.example:25565".into(),
                protocol: 777
            }
        );
        assert!(take_rejoin().is_none());

        // The rejoin speaks 26.3 and is told the same: nothing happens. Told
        // 26.4 at once: recorded, not rejoined.
        begin_join("hub.example", false);
        eternal_core::version::set_session_protocol(777);
        observe("Incompatible client! Please use 1.7.2-26.3");
        assert!(!rejoin_pending());
        observe("Incompatible client! Please use 26.4");
        assert_eq!(preferred("hub.example"), Some(native));
        assert!(!rejoin_pending());

        // The player joins again: a fresh attempt may rejoin.
        begin_join("hub.example", false);
        observe("Incompatible client! Please use 26.4");
        assert!(rejoin_pending());

        // After a transfer both addresses learn it.
        let _ = take_rejoin();
        begin_join("proxy.example", false);
        begin_join("backend.example:30000", true);
        eternal_core::version::set_session_protocol(native);
        observe("Please use 1.7.2-26.3");
        assert_eq!(preferred("proxy.example"), Some(777));
        assert_eq!(preferred("backend.example:30000"), Some(777));

        eternal_core::version::clear_session_protocol();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
