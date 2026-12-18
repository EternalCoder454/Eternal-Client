//! Eternal: chat extras. A repeated line stacks into one with a grey `(x3)`
//! after it; lines can carry the time they arrived; a line whose sender is
//! in the player list gets their face before it; right-clicking a line with
//! chat open copies it; Ctrl+F searches the backlog; and the backlog and what
//! you sent outlive a reconnect, what you sent a restart too.
//!
//! `ui/chat.rs` keeps its vanilla shape and calls in here at a few marked
//! points.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use eternal_text::text::rgb;
use eternal_text::text_span::TextSpan;

const GREY: [f32; 4] = [0.667, 0.667, 0.667, 1.0];
const DARK_GREY: [f32; 4] = [0.333, 0.333, 0.333, 1.0];

/// How far a line with a face moves right, in chat units: the 8px face and a
/// gap.
pub const HEAD_INDENT: f32 = 10.0;

/// A line's sender's face: not looked for yet, looked for and none found,
/// or the sender's UUID.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Head {
    #[default]
    Unresolved,
    None,
    Some(String),
}

impl Head {
    pub fn uuid(&self) -> Option<&str> {
        match self {
            Self::Some(uuid) => Some(uuid),
            _ => None,
        }
    }
}

/// A line's text, with no styling.
pub fn plain(spans: &[TextSpan]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

/// Whether the server already marks the sender itself: a 26.x player head
/// object anywhere in the line (`{"type": "object", "player": ...}`), or any
/// inline object (a head, a badge sprite) before the sender's name. Our own
/// face would then sit next to the server's, two icons for one sender.
pub fn server_marks_sender(spans: &[TextSpan]) -> bool {
    use eternal_text::text_span::InlineObject;
    if spans
        .iter()
        .any(|span| matches!(span.inline_object, Some(InlineObject::Player { .. })))
    {
        return true;
    }
    let text = plain(spans);
    let Some(name_end) = text.find(": ").or_else(|| text.find('>')) else {
        return false;
    };
    let mut offset = 0;
    for span in spans {
        if offset >= name_end {
            break;
        }
        if span.inline_object.is_some() {
            return true;
        }
        offset += span.text.len();
    }
    false
}

/// The local time as `HH:MM`, stamped on a line when it arrives.
pub fn clock() -> String {
    chrono::Local::now().format("%H:%M").to_string()
}

/// The spans shown before a line's own: its time, when timestamps are on.
pub fn prefix(time: &str, timestamps: bool) -> Option<TextSpan> {
    timestamps.then(|| TextSpan::new(format!("[{time}] "), DARK_GREY))
}

/// The span shown after a line repeated `repeats` times more.
pub fn suffix(repeats: u32) -> Option<TextSpan> {
    (repeats > 0).then(|| TextSpan::new(format!(" (x{})", repeats + 1), GREY))
}

/// The sender's name in a chat line, as servers commonly write it:
/// `<Name> hi` (vanilla), or `[Rank] Name: hi` and `Name: hi` (most
/// servers). `None` for anything else, such as a join message.
pub fn sender_name(text: &str) -> Option<&str> {
    let text = text.trim_start();
    if let Some(rest) = text.strip_prefix('<') {
        let end = rest.find('>')?;
        return valid_name(&rest[..end]);
    }
    let before = &text[..text.find(": ")?];
    // The last word before the colon, past any rank or prefix.
    let word = before
        .rsplit(|c: char| c.is_whitespace() || c == ']' || c == ')' || c == '|')
        .next()?;
    valid_name(word)
}

/// A Minecraft name: 1 to 16 letters, digits and underscores.
fn valid_name(name: &str) -> Option<&str> {
    let valid = (1..=16).contains(&name.len())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    valid.then_some(name)
}

/// Whether `text` holds `query`, ignoring case.
pub fn matches_search(text: &str, query: &str) -> bool {
    query.is_empty() || text.to_lowercase().contains(&query.to_lowercase())
}

/// The note shown above the input while searching.
pub const SEARCH_HINT: &str = "Searching chat. Ctrl+F or Enter to stop.";
/// The note shown by the cursor after a line was copied.
pub const COPIED: &str = "Copied";
/// How long [`COPIED`] shows, in seconds.
pub const COPIED_SECS: f32 = 1.0;

/// What a line carries over a reconnect.
pub struct KeptLine {
    pub spans: Vec<TextSpan>,
    pub received: Instant,
    pub time: String,
    pub repeats: u32,
    pub head: Head,
}

/// The chat of the last connection, handed to the next.
static KEPT: Mutex<Option<(Vec<KeptLine>, VecDeque<String>)>> = Mutex::new(None);
/// Where what you sent is kept between launches.
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Sets the folder `chat_history.json` lives in.
pub fn set_dir(dir: PathBuf) {
    *DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
}

fn history_path() -> Option<PathBuf> {
    let dir = DIR.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    Some(dir.join("chat_history.json"))
}

/// Keeps a connection's chat for the next one, and what was sent on disk.
#[cfg_attr(test, allow(dead_code))]
pub fn keep(lines: Vec<KeptLine>, sent: VecDeque<String>) {
    if let Some(path) = history_path()
        && !eternal_client_services::disk_writer::read_only()
        && let Ok(json) = serde_json::to_string(&sent)
    {
        // Eternal: by the writer thread through a temp file; this runs at
        // every disconnect, often as the game closes.
        eternal_client_services::disk_writer::write(path, json.into_bytes(), "chat history");
    }
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = Some((lines, sent));
}

/// Eternal: chat kept after the next connection's chat was built, as a
/// transfer does (the old game drops after the new one exists).
pub fn take_late() -> Option<Vec<KeptLine>> {
    let kept = KEPT.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    Some(kept.0)
}

/// The last connection's chat, or on the first connection of a launch, what
/// was sent before it.
pub fn restore() -> (Vec<KeptLine>, VecDeque<String>) {
    if let Some(kept) = KEPT.lock().unwrap_or_else(|e| e.into_inner()).take() {
        return kept;
    }
    eternal_client_services::disk_writer::flush();
    // Eternal: line by line, keeping the newest the chat keeps: one bad
    // entry lost the whole history, and an edited file grew it unbounded.
    let lines: Vec<serde_json::Value> = history_path()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let skip = lines.len().saturating_sub(super::chat::MAX_MESSAGES);
    let sent = lines
        .into_iter()
        .skip(skip)
        .filter_map(|line| match line {
            serde_json::Value::String(text) => Some(text),
            _ => None,
        })
        .collect();
    (Vec::new(), sent)
}

/// Eternal: where the player died, as a chat line only they see (no
/// marker is drawn in the world). Right-click copies it, as any line.
pub fn death_line(x: f64, y: f64, z: f64, dimension: &str) -> Vec<TextSpan> {
    let place = match dimension {
        "minecraft:overworld" => "the Overworld".to_owned(),
        "minecraft:the_nether" => "the Nether".to_owned(),
        "minecraft:the_end" => "the End".to_owned(),
        other => other.rsplit(':').next().unwrap_or(other).replace('_', " "),
    };
    vec![
        TextSpan::new("You died at ".to_owned(), rgb(0xAAAAAA)),
        TextSpan::new(
            format!("{}, {}, {}", x.floor(), y.floor(), z.floor()),
            rgb(0xFFFF55),
        ),
        TextSpan::new(format!(" in {place}"), rgb(0xAAAAAA)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn senders_are_found_where_servers_put_them() {
        assert_eq!(sender_name("<Steve> hello"), Some("Steve"));
        assert_eq!(sender_name("[MVP+] Alex_2: gg"), Some("Alex_2"));
        assert_eq!(sender_name("Guild > [VIP] Bob: hi: there"), Some("Bob"));
        assert_eq!(sender_name("Notch: hi"), Some("Notch"));
        assert_eq!(sender_name("Steve joined the game"), None);
        // A word before a colon is only a guess; the player list decides.
        assert_eq!(sender_name("Time left: 5 minutes"), Some("left"));
        assert_eq!(sender_name("<not a name!> hi"), None);
    }

    #[test]
    fn a_server_mark_by_the_name_replaces_our_face() {
        use eternal_text::text_span::InlineObject;
        let span = |text: &str| TextSpan::new(text.to_owned(), GREY);
        let object = |object: InlineObject| TextSpan {
            inline_object: Some(object),
            ..span("\u{FFFC}")
        };
        let badge = || InlineObject::AtlasSprite {
            atlas: "minecraft:gui".to_owned(),
            sprite: "rank".to_owned(),
        };
        let head = || InlineObject::Player {
            uuid: None,
            name: Some("Fibil".to_owned()),
            textures: None,
            hat: true,
        };
        // An icon the server puts before the name, as the user's server does.
        assert!(server_marks_sender(&[object(badge()), span(" Fibil: hi")]));
        // A player head anywhere.
        assert!(server_marks_sender(&[
            span("Fibil "),
            object(head()),
            span(": hi")
        ]));
        // A sprite inside the message itself is the message's, not a mark.
        assert!(!server_marks_sender(&[
            span("Fibil: look "),
            object(badge())
        ]));
        assert!(!server_marks_sender(&[span("<Steve> hello")]));
    }

    #[test]
    fn repeats_count_the_first_too() {
        assert!(suffix(0).is_none());
        assert_eq!(suffix(2).unwrap().text, " (x3)");
    }

    #[test]
    fn search_ignores_case() {
        assert!(matches_search("Hello World", "world"));
        assert!(!matches_search("Hello", "bye"));
        assert!(matches_search("anything", ""));
    }
}
