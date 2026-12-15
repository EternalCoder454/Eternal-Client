//! Eternal: chat mention highlight and ping. A chat line that names the local
//! player (or an extra keyword) gets a soft gold tint behind it and, at most
//! once a second, a quiet ping. Lines you sent yourself, lines the client
//! wrote, and the history a server replays just after joining never ping.
//!
//! `ui/chat.rs` keeps its vanilla shape and calls in here at a few marked
//! points.

use std::time::{Duration, Instant};

/// The tint behind a mentioning line, before the line's own fade.
pub(crate) const HIGHLIGHT: [f32; 4] = [1.0, 0.78, 0.2, 0.2];

/// The ping: vanilla's experience orb pickup, which is short and soft, at a
/// low volume.
pub(crate) const PING_SOUND: &str = "entity.experience_orb.pickup";
pub(crate) const PING_VOLUME: f32 = 0.25;

/// Plays the ping.
pub(crate) fn ping(audio: &crate::audio::AudioEngine) {
    audio.play_ui_sound(PING_SOUND, PING_VOLUME, 1.0);
}

/// At most one ping this often.
const PING_GAP: Duration = Duration::from_secs(1);

/// Lines arriving this soon after joining are the server's history replay:
/// highlighted, never pinged.
const JOIN_GRACE: Duration = Duration::from_secs(3);

/// What the chat knows to match against, and when it last pinged.
#[derive(Debug)]
pub(crate) struct Mentions {
    name: String,
    keywords: Vec<String>,
    joined: Instant,
    last_ping: Option<Instant>,
    ping_pending: bool,
}

impl Mentions {
    pub(crate) fn new() -> Self {
        Self {
            name: String::new(),
            keywords: Vec::new(),
            joined: Instant::now(),
            last_ping: None,
            ping_pending: false,
        }
    }

    pub(crate) fn set_name(&mut self, name: &str) {
        if self.name != name {
            self.name = name.to_owned();
        }
    }

    #[allow(dead_code)]
    pub(crate) fn set_keywords(&mut self, keywords: Vec<String>) {
        self.keywords = keywords;
    }

    /// Whether `text`, a line of kind `own`-or-not, mentions the player.
    /// `own` is set for player chat the local player sent; system lines that
    /// echo `<name> ...` count as own too.
    pub(crate) fn matches(&self, text: &str, own: bool) -> bool {
        if own || is_own_echo(text, &self.name) {
            return false;
        }
        // Eternal: only the message counts, never who sent it: a server's
        // `[Rank] Name: text` from you is your own line, and someone else's
        // name in front is no mention. A line with no sender that starts
        // with your name is about you (`Name joined the game`), not to you.
        let body = match split_sender(text) {
            Some((sender, _)) if mentions_word(sender, &self.name) => return false,
            Some((_, body)) => body,
            None => strip_leading_word(text, &self.name),
        };
        let mut words: Vec<&str> = self.keywords.iter().map(String::as_str).collect();
        words.push(&self.name);
        mentions_any(body, &words)
    }

    /// Notes a mentioning line arriving at `now`; whether it should ping.
    pub(crate) fn note(&mut self, now: Instant, ping_enabled: bool) {
        if !ping_enabled || now.duration_since(self.joined) < JOIN_GRACE {
            return;
        }
        if self
            .last_ping
            .is_some_and(|last| now.duration_since(last) < PING_GAP)
        {
            return;
        }
        self.last_ping = Some(now);
        self.ping_pending = true;
    }

    /// True once per ping owed.
    pub(crate) fn take_ping(&mut self) -> bool {
        std::mem::take(&mut self.ping_pending)
    }

    #[cfg(test)]
    fn joined_ago(&mut self, ago: Duration) {
        self.joined = Instant::now().checked_sub(ago).unwrap_or(self.joined);
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `text` holds `word` as a whole word, ignoring case: `steve`
/// matches `@Steve,` but not `Steven` or `mysteve`.
pub(crate) fn mentions_word(text: &str, word: &str) -> bool {
    let word = word.trim();
    if word.is_empty() {
        return false;
    }
    let text = text.to_lowercase();
    let word = word.to_lowercase();
    let mut from = 0;
    while let Some(found) = text[from..].find(&word) {
        let start = from + found;
        let end = start + word.len();
        let before = text[..start].chars().next_back();
        let after = text[end..].chars().next();
        if !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char) {
            return true;
        }
        // Step past this hit's first character.
        from = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn mentions_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| mentions_word(text, word))
}

/// Eternal: the separators servers put after a chat line's sender.
const SENDER_ENDS: [&str; 4] = [": ", "> ", "» ", " | "];
/// How far into a line a sender may end, in bytes.
const MAX_SENDER: usize = 64;

/// Eternal: a chat line's sender part and its message, when the line reads
/// like `<Name> text`, `[Rank] Name: text` or `Name » text`.
fn split_sender(text: &str) -> Option<(&str, &str)> {
    let (at, sep) = SENDER_ENDS
        .iter()
        .filter_map(|sep| text.find(sep).map(|at| (at, *sep)))
        .filter(|&(at, _)| at > 0 && at <= MAX_SENDER)
        .min_by_key(|&(at, _)| at)?;
    Some((&text[..at], &text[at + sep.len()..]))
}

/// Eternal: `text` without its first word when that word is `name`.
fn strip_leading_word<'a>(text: &'a str, name: &str) -> &'a str {
    let trimmed = text.trim_start();
    let end = trimmed
        .char_indices()
        .find(|&(_, c)| !is_word_char(c))
        .map_or(trimmed.len(), |(i, _)| i);
    if !name.is_empty() && trimmed[..end].eq_ignore_ascii_case(name.trim()) {
        &trimmed[end..]
    } else {
        text
    }
}

/// A system line echoing your own message, vanilla's `<name> text`.
fn is_own_echo(text: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    text.trim_start()
        .strip_prefix('<')
        .and_then(|rest| rest.split_once('>'))
        .is_some_and(|(sender, _)| sender.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mentions(name: &str) -> Mentions {
        let mut m = Mentions::new();
        m.set_name(name);
        m
    }

    #[test]
    fn whole_words_only() {
        assert!(mentions_word("hello @steve, hi", "Steve"));
        assert!(mentions_word("Steve", "steve"));
        assert!(mentions_word("hey steve!", "Steve"));
        assert!(!mentions_word("Steven is here", "Steve"));
        assert!(!mentions_word("mysteve", "Steve"));
        assert!(!mentions_word("steve_2 here", "Steve"));
        assert!(mentions_word("Steven and Steve", "Steve"));
        assert!(!mentions_word("anything", ""));
    }

    #[test]
    fn case_is_ignored() {
        let m = mentions("Tester");
        assert!(m.matches("<Alice> TESTER look", false));
        assert!(m.matches("<Alice> tester look", false));
        assert!(!m.matches("<Alice> nothing here", false));
    }

    #[test]
    fn own_messages_never_match() {
        let m = mentions("Tester");
        assert!(!m.matches("<Alice> Tester hi", true));
        assert!(!m.matches("<Tester> I am Tester", false));
        assert!(!m.matches("<tester> I am Tester", false));
        // Someone else's line quoting `<Tester>` later in the text still
        // matches.
        assert!(m.matches("<Alice> ask <Tester>", false));
    }

    #[test]
    fn the_sender_part_never_matches() {
        let m = mentions("Tester");
        // A server's own format, sent by us.
        assert!(!m.matches("[VIP] Tester: hello all", false));
        assert!(!m.matches("Tester » hi", false));
        assert!(!m.matches("[Lobby] [MVP+] Tester: gg Tester", false));
        // Someone else's, naming us in the message.
        assert!(m.matches("[VIP] Alice: hi Tester", false));
        assert!(m.matches("Alice » tester you there", false));
        assert!(!m.matches("[VIP] Alice: hi all", false));
    }

    #[test]
    fn a_line_about_us_is_no_mention() {
        let m = mentions("Tester");
        assert!(!m.matches("Tester joined the game", false));
        assert!(!m.matches("Tester was slain by Zombie", false));
        assert!(m.matches("Alice was slain by Tester", false));
    }

    #[test]
    fn keywords_match_too() {
        let mut m = mentions("Tester");
        m.set_keywords(vec!["Raid".into(), " ".into()]);
        assert!(m.matches("<Alice> raid at dawn", false));
        assert!(!m.matches("<Alice> raided", false));
    }

    #[test]
    fn ping_is_rate_limited_and_waits_out_the_join() {
        let mut m = mentions("Tester");
        let now = Instant::now();
        m.note(now, true);
        assert!(!m.take_ping(), "join grace");
        m.joined_ago(Duration::from_secs(10));
        m.note(now, false);
        assert!(!m.take_ping(), "sound off");
        m.note(now, true);
        assert!(m.take_ping());
        m.note(now + Duration::from_millis(500), true);
        assert!(!m.take_ping(), "too soon");
        m.note(now + Duration::from_millis(1200), true);
        assert!(m.take_ping());
    }
}
