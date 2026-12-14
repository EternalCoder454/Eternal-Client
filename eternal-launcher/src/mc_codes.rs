//! Minecraft's legacy formatting codes in log lines: `§` (or `&` followed by
//! a valid code, as plugins write them) with `0`-`f` for the 16 colours,
//! `k`-`o` for styles and `r` to reset, plus hex colours as `§x§R§R§G§G§B§B`
//! or `§#RRGGBB` / `&#RRGGBB`. The codes are taken out of the text and kept
//! as styled ranges, so the log view draws chat as the game did.

use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct McStyle {
    /// `None` keeps the line's own colour.
    pub rgb: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McRun {
    pub range: Range<usize>,
    pub style: McStyle,
}

fn named(code: char) -> Option<u32> {
    Some(match code {
        // Black and dark blue are lifted, with dark red and purple, to read on
        // the log's #1b1c1f.
        '0' => 0x6b6e75,
        '1' => 0x6a7dff,
        '2' => 0x00AA00,
        '3' => 0x00AAAA,
        '4' => 0xdd4040,
        '5' => 0xc050c0,
        '6' => 0xFFAA00,
        '7' => 0xAAAAAA,
        '8' => 0x7d8086,
        '9' => 0x5555FF,
        'a' => 0x55FF55,
        'b' => 0x55FFFF,
        'c' => 0xFF5555,
        'd' => 0xFF55FF,
        'e' => 0xFFFF55,
        'f' => 0xFFFFFF,
        _ => return None,
    })
}

/// `§x§R§R§G§G§B§B` starting at `chars[i]` (the `§`); the colour and how many
/// chars it spans.
fn bukkit_hex(chars: &[char], i: usize, marker: char) -> Option<(u32, usize)> {
    let mut hex = String::new();
    for k in 0..6 {
        let at = i + 2 + k * 2;
        if chars.get(at) != Some(&marker) {
            return None;
        }
        let d = *chars.get(at + 1)?;
        d.is_ascii_hexdigit().then_some(())?;
        hex.push(d);
    }
    Some((u32::from_str_radix(&hex, 16).ok()?, 14))
}

/// `§#RRGGBB` starting at `chars[i]`.
fn hash_hex(chars: &[char], i: usize) -> Option<(u32, usize)> {
    let hex: String = chars.get(i + 2..i + 8)?.iter().collect();
    hex.chars().all(|c| c.is_ascii_hexdigit()).then_some(())?;
    Some((u32::from_str_radix(&hex, 16).ok()?, 8))
}

/// The text without its codes, and the styled runs (byte ranges in that
/// text). A line with no codes comes back unchanged with no runs.
pub fn parse(text: String) -> (String, Vec<McRun>) {
    if !text.contains('§') && !text.contains('&') {
        return (text, Vec::new());
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut runs: Vec<McRun> = Vec::new();
    let mut style = McStyle::default();
    let mut run_start = 0;
    let mut found = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).map(|n| n.to_ascii_lowercase());
        let mut new_style = None;
        let mut used = 0;
        if (c == '§' || c == '&')
            && let Some(n) = next
        {
            if n == 'x'
                && let Some((rgb, len)) = bukkit_hex(&chars, i, c)
            {
                new_style = Some(McStyle {
                    rgb: Some(rgb),
                    ..McStyle::default()
                });
                used = len;
            } else if n == '#'
                && let Some((rgb, len)) = hash_hex(&chars, i)
            {
                new_style = Some(McStyle {
                    rgb: Some(rgb),
                    ..McStyle::default()
                });
                used = len;
            } else if let Some(rgb) = named(n) {
                new_style = Some(McStyle {
                    rgb: Some(rgb),
                    ..McStyle::default()
                });
                used = 2;
            } else if matches!(n, 'k'..='o' | 'r') {
                let mut s = style;
                match n {
                    'l' => s.bold = true,
                    'm' => s.strikethrough = true,
                    'n' => s.underline = true,
                    'o' => s.italic = true,
                    'r' => s = McStyle::default(),
                    _ => {}
                }
                new_style = Some(s);
                used = 2;
            }
        }
        if let Some(s) = new_style {
            found = true;
            if out.len() > run_start && style != McStyle::default() {
                runs.push(McRun {
                    range: run_start..out.len(),
                    style,
                });
            }
            run_start = out.len();
            style = s;
            i += used;
            continue;
        }
        out.push(c);
        i += 1;
    }
    if !found {
        return (text, Vec::new());
    }
    if out.len() > run_start && style != McStyle::default() {
        runs.push(McRun {
            range: run_start..out.len(),
            style,
        });
    }
    (out, runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_hex_and_styles() {
        let (text, runs) = parse("§a[VIP] §r§x§1§2§3§4§5§6§lName§r: hi".into());
        assert_eq!(text, "[VIP] Name: hi");
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].range, 0..6);
        assert_eq!(runs[0].style.rgb, Some(0x55FF55));
        assert_eq!(runs[1].range, 6..10);
        assert_eq!(runs[1].style.rgb, Some(0x123456));
        assert!(runs[1].style.bold);
    }

    #[test]
    fn ampersand_and_hash_hex() {
        let (text, runs) = parse("&#FF0000red &cpink".into());
        assert_eq!(text, "red pink");
        assert_eq!(runs[0].style.rgb, Some(0xFF0000));
        assert_eq!(runs[1].style.rgb, Some(0xFF5555));
    }

    #[test]
    fn plain_ampersands_stay() {
        let (text, runs) = parse("salt & pepper &z".into());
        assert_eq!(text, "salt & pepper &z");
        assert!(runs.is_empty());
    }

    #[test]
    fn multibyte_text_keeps_byte_ranges() {
        let (text, runs) = parse("§b✦ star".into());
        assert_eq!(&text[runs[0].range.clone()], "✦ star");
    }
}
