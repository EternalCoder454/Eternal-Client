//! The game's output, a line at a time, as the log view shows it: ANSI
//! colour codes stripped, and a `tracing` line split into its timestamp,
//! level, target and message. A line without a level (a continuation, a
//! stack trace, a panic) takes the level of the line before it, so it is
//! coloured and filtered with it.

use std::collections::VecDeque;
use std::ops::Range;

/// The most lines the view keeps; older ones are dropped (the log file keeps
/// them all).
pub const MAX_LINES: usize = 200_000;

/// A longer line is cut, for display only, so shaping it stays cheap.
const MAX_LINE_BYTES: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl Level {
    /// `tracing`'s level names, and `PANIC`, which the game's own panic hook
    /// writes.
    pub fn parse(token: &str) -> Option<Self> {
        Some(match token {
            "ERROR" | "PANIC" => Self::Error,
            "WARN" => Self::Warn,
            "INFO" => Self::Info,
            "DEBUG" => Self::Debug,
            "TRACE" => Self::Trace,
            _ => return None,
        })
    }
}

/// Who wrote a line: the game, or the launcher (its start and exit notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Game,
    Launcher,
}

#[derive(Clone, Debug)]
pub struct LogLine {
    /// The line with its colour codes gone and tabs expanded.
    pub text: String,
    /// The timestamp token, when the line starts with one.
    pub time: Option<Range<usize>>,
    /// The line's own level, when it has one.
    pub level: Option<Level>,
    /// What it is coloured and filtered as: its own level, `Error` for a
    /// panic, or else the level of the line before.
    pub effective: Level,
    /// Where the text after the level starts: the target, then the message.
    pub body: usize,
    /// The target (with any spans before it) and its colon.
    pub target: Option<Range<usize>>,
    pub source: Source,
    /// Minecraft colour/style runs (from `§` codes), byte ranges in `text`.
    pub mc: Vec<crate::mc_codes::McRun>,
}

impl LogLine {
    /// Parses one line of output (colour codes already stripped); `previous`
    /// is the level the line before was shown with.
    pub fn parse(raw: &str, previous: Level, source: Source) -> Self {
        let (text, mc) = crate::mc_codes::parse(clean(raw));
        let mut line = Self {
            mc,
            time: None,
            level: None,
            effective: previous,
            body: 0,
            target: None,
            source,
            text,
        };
        line.split();
        if line.text.contains("panicked at") {
            line.effective = Level::Error;
        }
        line
    }

    /// A note from the launcher, such as how the game exited.
    pub fn note(text: &str, level: Level) -> Self {
        Self {
            text: clean(text),
            time: None,
            level: None,
            effective: level,
            body: 0,
            target: None,
            source: Source::Launcher,
            mc: Vec::new(),
        }
    }

    fn split(&mut self) {
        let s = self.text.as_str();
        // An indented line carries on the one before.
        if s.starts_with(char::is_whitespace) {
            return;
        }
        let mut next = token(s, 0);
        if let Some(t) = next.clone()
            && looks_like_time(&s[t.clone()])
        {
            self.time = Some(t.clone());
            self.body = skip_spaces(s, t.end);
            next = token(s, t.end);
        }
        let Some(t) = next else { return };
        let Some(level) = Level::parse(&s[t.clone()]) else {
            return;
        };
        self.level = Some(level);
        self.effective = level;
        self.body = skip_spaces(s, t.end);
        if let Some(end) = target_end(&s[self.body..]) {
            self.target = Some(self.body..self.body + end + 1);
        }
    }

    /// The text after the timestamp and level.
    pub fn body(&self) -> &str {
        &self.text[self.body..]
    }

    /// The time of day of the timestamp, to the millisecond, as `tracing`
    /// wrote it (UTC): `2026-12-13T06:29:01.123456Z` shows as `06:29:01.123`.
    pub fn short_time(&self) -> Option<&str> {
        let full = &self.text[self.time.clone()?];
        let time = full.split_once('T').map_or(full, |(_, t)| t);
        let time = time.trim_end_matches('Z');
        // Cut the fraction to milliseconds, and drop any offset after it.
        Some(match time.find('.') {
            Some(dot) => {
                let digits = time[dot + 1..]
                    .bytes()
                    .take_while(u8::is_ascii_digit)
                    .count();
                &time[..dot + 1 + digits.min(3)]
            }
            None => time.find(['+', '-']).map_or(time, |offset| &time[..offset]),
        })
    }
}

/// Strips ANSI escape sequences (colours, and any other CSI or OSC
/// sequence) and control characters other than tabs.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                // CSI: parameters, then a final byte in @..~.
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ESC \.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' {
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                // A two-character escape.
                _ => {}
            },
            '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Strips colour codes, expands tabs and cuts an overlong line.
fn clean(raw: &str) -> String {
    let stripped = strip_ansi(raw.trim_end_matches(['\n', '\r']));
    let mut text = if stripped.contains('\t') {
        stripped.replace('\t', "    ")
    } else {
        stripped
    };
    if text.len() > MAX_LINE_BYTES {
        let mut cut = MAX_LINE_BYTES;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push('…');
    }
    text
}

/// The space-separated token starting at or after `from`.
fn token(s: &str, from: usize) -> Option<Range<usize>> {
    let start = skip_spaces(s, from);
    if start >= s.len() {
        return None;
    }
    let end = s[start..].find(' ').map_or(s.len(), |i| start + i);
    Some(start..end)
}

fn skip_spaces(s: &str, from: usize) -> usize {
    from + s[from..].len() - s[from..].trim_start_matches(' ').len()
}

/// An RFC 3339 timestamp (`2026-12-13T06:29:01.123Z`) or a bare time of day
/// (`06:29:01.123`).
fn looks_like_time(token: &str) -> bool {
    let b = token.as_bytes();
    let digits = |r: Range<usize>| b.get(r).is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    let date = b.len() >= 10 && digits(0..4) && b[4] == b'-' && digits(5..7) && b[7] == b'-';
    let time = b.len() >= 8 && digits(0..2) && b[2] == b':' && digits(3..5) && b[5] == b':';
    date || time
}

/// Where the target ends in the text after a level: `tracing` writes
/// `[span{fields}:]...target: message`. Returns the index of the colon.
fn target_end(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut depth = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            // Message text came first: there's no target.
            b' ' if depth == 0 => return None,
            b':' if depth == 0 => {
                let ends = matches!(bytes.get(i + 1), None | Some(b' '));
                if ends && i > 0 && is_target(&rest[..i]) {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Spans and a module path: identifiers joined by colons, with `{...}`
/// field groups dropped.
fn is_target(head: &str) -> bool {
    let mut depth = 0usize;
    let mut skeleton = String::with_capacity(head.len());
    for c in head.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            c if depth == 0 => skeleton.push(c),
            _ => {}
        }
    }
    let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':');
    skeleton
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && skeleton.chars().all(valid)
        && !skeleton.ends_with(':')
}

/// Case-insensitive search: the byte ranges of `needle` in `hay`. An ASCII
/// needle finds every match; any other only says whether there is one.
pub fn find_all(hay: &str, needle: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    if needle.is_empty() {
        return found;
    }
    if needle.is_ascii() {
        let (h, n) = (hay.as_bytes(), needle.as_bytes());
        let mut i = 0;
        while i + n.len() <= h.len() {
            if h[i..i + n.len()].eq_ignore_ascii_case(n) {
                found.push(i..i + n.len());
                i += n.len();
            } else {
                i += 1;
            }
        }
    } else if hay.to_lowercase().contains(&needle.to_lowercase()) {
        found.push(0..0);
    }
    found
}

pub fn contains(hay: &str, needle: &str) -> bool {
    needle.is_empty() || !find_all(hay, needle).is_empty()
}

/// The lines kept in memory, at most `cap`, each with a sequence number that
/// stays put as older lines are dropped.
pub struct LogBuffer {
    lines: VecDeque<LogLine>,
    /// The sequence number of `lines[0]`.
    first: u64,
    cap: usize,
}

impl LogBuffer {
    pub fn new(cap: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            first: 0,
            cap: cap.max(1),
        }
    }

    /// Adds a line of the game's output, parsed in the light of the one
    /// before. Returns its sequence number.
    pub fn push_raw(&mut self, raw: &str) -> u64 {
        let previous = self
            .lines
            .back()
            .filter(|l| l.source == Source::Game)
            .map_or(Level::Info, |l| l.effective);
        self.push(LogLine::parse(raw, previous, Source::Game))
    }

    pub fn push(&mut self, line: LogLine) -> u64 {
        self.lines.push_back(line);
        while self.lines.len() > self.cap {
            self.lines.pop_front();
            self.first += 1;
        }
        self.end() - 1
    }

    pub fn get(&self, seq: u64) -> Option<&LogLine> {
        let i = seq.checked_sub(self.first)?;
        self.lines.get(usize::try_from(i).ok()?)
    }

    /// The oldest line still kept.
    pub fn first(&self) -> u64 {
        self.first
    }

    /// One past the newest line.
    pub fn end(&self) -> u64 {
        self.first + self.lines.len() as u64
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn clear(&mut self) {
        self.first = self.end();
        self.lines.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = (u64, &LogLine)> {
        (self.first..).zip(self.lines.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLOURED: &str = "\x1b[2m2026-12-13T18:09:52.502825Z\x1b[0m \x1b[32m INFO\x1b[0m \
        \x1b[2mpomme_client::audio\x1b[0m\x1b[2m:\x1b[0m OpenAL audio initialized";

    fn parse(s: &str) -> LogLine {
        LogLine::parse(s, Level::Info, Source::Game)
    }

    #[test]
    fn strips_ansi() {
        assert_eq!(
            strip_ansi(COLOURED),
            "2026-12-13T18:09:52.502825Z  INFO pomme_client::audio: OpenAL audio initialized"
        );
        assert_eq!(strip_ansi("\x1b[1;31mred\x1b[0m plain"), "red plain");
        assert_eq!(strip_ansi("\x1b]0;title\x07after"), "after");
        assert_eq!(strip_ansi("\x1b]8;;http://x\x1b\\link"), "link");
        assert_eq!(strip_ansi("bell\x07 and\ttab"), "bell and\ttab");
    }

    #[test]
    fn parses_a_coloured_tracing_line() {
        let line = parse(COLOURED);
        assert_eq!(line.level, Some(Level::Info));
        assert_eq!(line.effective, Level::Info);
        assert_eq!(line.short_time(), Some("18:09:52.502"));
        assert_eq!(
            &line.text[line.target.clone().unwrap()],
            "pomme_client::audio:"
        );
        assert_eq!(line.body(), "pomme_client::audio: OpenAL audio initialized");
    }

    #[test]
    fn parses_each_level() {
        for (name, level) in [
            ("ERROR", Level::Error),
            (" WARN", Level::Warn),
            (" INFO", Level::Info),
            ("DEBUG", Level::Debug),
            ("TRACE", Level::Trace),
        ] {
            let line = parse(&format!("2026-12-13T06:29:01.123Z {name} a::b: hi"));
            assert_eq!(line.level, Some(level), "{name}");
            assert_eq!(line.body(), "a::b: hi");
        }
    }

    #[test]
    fn finds_the_target_after_spans_and_keeps_colons_in_the_message() {
        let line = parse(
            "2026-12-13T06:29:01Z  WARN conn{addr=1.2.3.4:25565 id=7}:pomme_client::net: lost: timed out",
        );
        assert_eq!(
            &line.text[line.target.clone().unwrap()],
            "conn{addr=1.2.3.4:25565 id=7}:pomme_client::net:"
        );
        assert!(line.body().ends_with("lost: timed out"));

        let line = parse("2026-12-13T06:29:01Z  INFO gilrs: Gamepad: connected");
        assert_eq!(&line.text[line.target.clone().unwrap()], "gilrs:");

        // No target: a message with a colon later on.
        let line = parse("2026-12-13T06:29:01Z  INFO hello there: world");
        assert_eq!(line.target, None);
        assert_eq!(line.body(), "hello there: world");
    }

    #[test]
    fn short_time_handles_offsets_and_bare_times() {
        assert_eq!(
            parse("2026-12-13T06:29:01+00:00 PANIC boom").short_time(),
            Some("06:29:01")
        );
        assert_eq!(
            parse("2026-12-13T06:29:01.5+00:00 PANIC boom").short_time(),
            Some("06:29:01.5")
        );
        let bare = parse("06:29:01.123456 ERROR x: y");
        assert_eq!(bare.short_time(), Some("06:29:01.123"));
        assert_eq!(bare.level, Some(Level::Error));
    }

    #[test]
    fn continuation_lines_take_the_level_before() {
        let mut buffer = LogBuffer::new(100);
        buffer.push_raw("2026-12-13T06:29:01Z  WARN gilrs::gamepad: No mapping found");
        let cont = buffer.push_raw("\tDefault mapping will be used.");
        let line = buffer.get(cont).unwrap();
        assert_eq!(line.level, None);
        assert_eq!(line.effective, Level::Warn);
        assert_eq!(line.time, None);
        assert_eq!(line.text, "    Default mapping will be used.");
        assert_eq!(line.body(), line.text);

        // A plain line with no level carries the colour on too.
        let plain = buffer.push_raw("To return to the lobby, run /lobby");
        assert_eq!(buffer.get(plain).unwrap().effective, Level::Warn);

        // A launcher note doesn't pass its level on.
        buffer.push(LogLine::note("The game exited", Level::Error));
        let after = buffer.push_raw("plain");
        assert_eq!(buffer.get(after).unwrap().effective, Level::Info);
    }

    #[test]
    fn a_panic_is_red_and_so_is_what_follows() {
        let mut buffer = LogBuffer::new(100);
        buffer.push_raw("2026-12-13T06:29:01Z DEBUG a: fine");
        let panic = buffer.push_raw("thread 'main' panicked at src/app/mod.rs:10:5:");
        let message = buffer.push_raw("index out of bounds");
        let note = buffer.push_raw("note: run with `RUST_BACKTRACE=1`");
        for seq in [panic, message, note] {
            assert_eq!(buffer.get(seq).unwrap().effective, Level::Error);
        }
        let next = buffer.push_raw("2026-12-13T06:29:02Z  INFO a: back");
        assert_eq!(buffer.get(next).unwrap().effective, Level::Info);
    }

    #[test]
    fn caps_the_lines_kept() {
        let mut buffer = LogBuffer::new(3);
        for i in 0..5 {
            assert_eq!(buffer.push_raw(&format!("line {i}")), i);
        }
        assert_eq!(buffer.len(), 3);
        assert_eq!(buffer.first(), 2);
        assert_eq!(buffer.end(), 5);
        assert!(buffer.get(1).is_none());
        assert_eq!(buffer.get(2).unwrap().text, "line 2");
        assert_eq!(buffer.get(4).unwrap().text, "line 4");
        assert!(buffer.get(5).is_none());
        let seqs: Vec<u64> = buffer.iter().map(|(s, _)| s).collect();
        assert_eq!(seqs, [2, 3, 4]);

        buffer.clear();
        assert!(buffer.is_empty());
        assert_eq!(buffer.push_raw("after"), 5);
        assert_eq!(buffer.end(), 6);
        assert_eq!(MAX_LINES, 200_000);
    }

    #[test]
    fn cuts_overlong_lines_on_a_char_boundary() {
        let long = "é".repeat(MAX_LINE_BYTES);
        let line = parse(&long);
        assert!(line.text.len() <= MAX_LINE_BYTES + '…'.len_utf8());
        assert!(line.text.ends_with('…'));
    }

    #[test]
    fn searches_case_insensitively() {
        assert_eq!(find_all("Foo foo FOO", "foo"), [0..3, 4..7, 8..11]);
        assert!(contains("anything", ""));
        assert!(!contains("abc", "x"));
        assert!(contains("Grüße", "GRÜ"));
    }
}
