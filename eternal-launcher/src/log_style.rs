//! How the log view dresses a line: its colours (all from the theme) and the
//! short forms of its target.

use crate::log_line::Level;
use crate::theme::{ERROR_TEXT, FAINT, INFO_TEXT, TIME, WARNING};

/// The colour of a level's text, and of its filter chip.
pub fn level_colour(level: Level) -> u32 {
    match level {
        Level::Error => ERROR_TEXT,
        Level::Warn => WARNING,
        Level::Info => INFO_TEXT,
        Level::Debug | Level::Trace => FAINT,
    }
}

/// The colour of the level's own label: quiet for the common levels.
pub fn label_colour(level: Level) -> u32 {
    match level {
        Level::Error | Level::Warn => level_colour(level),
        _ => TIME,
    }
}

/// Three letters, so the column stays narrow.
pub fn short_level(level: Level) -> &'static str {
    match level {
        Level::Error => "ERR",
        Level::Warn => "WRN",
        Level::Info => "INF",
        Level::Debug => "DBG",
        Level::Trace => "TRC",
    }
}

/// A target such as `conn{addr=1.2.3.4:25565}:pomme_client::net::conn:` as
/// `net::conn`: span fields dropped, the crate name dropped, and at most the
/// last two path segments kept.
pub fn short_target(target: &str) -> String {
    let mut plain = String::with_capacity(target.len());
    let mut depth = 0usize;
    for c in target.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            c if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let plain = plain.trim_end_matches(':');
    // After spans, the module path follows the last `:` that isn't part of
    // a `::`.
    let bytes = plain.as_bytes();
    let single = (0..bytes.len()).rev().find(|&i| {
        bytes[i] == b':' && (i == 0 || bytes[i - 1] != b':') && bytes.get(i + 1) != Some(&b':')
    });
    let path = single.map_or(plain, |i| &plain[i + 1..]);
    let mut segments: Vec<&str> = path.split("::").filter(|s| !s.is_empty()).collect();
    // The game's own crate name says nothing.
    if segments.len() > 1 && segments[0] == "pomme_client" {
        segments.remove(0);
    }
    let keep = segments.len().saturating_sub(2);
    let start = if segments.len() > 2 { keep } else { 0 };
    let short = segments[start..].join("::");
    // A lone crate name is still the best there is.
    if short.is_empty() {
        plain.to_string()
    } else {
        short
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_targets() {
        assert_eq!(short_target("pomme_client::audio:"), "audio");
        assert_eq!(short_target("pomme_client::net::conn:"), "net::conn");
        assert_eq!(short_target("gilrs:"), "gilrs");
        assert_eq!(
            short_target("conn{addr=1.2.3.4:25565 id=7}:pomme_client::net:"),
            "net"
        );
        assert_eq!(
            short_target("a{x=1}:b{y=2}:pomme_client::net::conn::pool:"),
            "conn::pool"
        );
    }

    #[test]
    fn each_level_has_a_label_and_colour() {
        for l in [
            Level::Error,
            Level::Warn,
            Level::Info,
            Level::Debug,
            Level::Trace,
        ] {
            assert_eq!(short_level(l).len(), 3);
            assert_ne!(level_colour(l), 0);
        }
    }
}
