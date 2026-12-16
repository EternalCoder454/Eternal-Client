//! Eternal: the vanilla `§` formatting codes in a book page, as text edits.
//! The pages stay plain strings with the codes in them, which is what the
//! server stores; this module reads them into styled characters, changes a
//! range's style, and writes them back with as few codes as it can. Codes
//! are vanilla's: a colour resets the formats before it, `§r` resets all.

use eternal_text::text::{TextSpan, legacy_rgb};

use crate::ui::common;

/// The section sign that starts a code (`ChatFormatting.PREFIX_CODE`).
pub const SECTION: char = '\u{a7}';

/// The 16 vanilla colours, by code character, for the palette.
pub const COLORS: [char; 16] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f',
];

/// What a character looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub color: Option<char>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub obfuscated: bool,
}

impl Style {
    fn flags(self) -> [bool; 5] {
        [
            self.bold,
            self.italic,
            self.underline,
            self.strike,
            self.obfuscated,
        ]
    }

    /// The codes that draw this style from the default one.
    fn codes(self) -> String {
        let mut out = String::new();
        if let Some(color) = self.color {
            out.push(SECTION);
            out.push(color);
        }
        for (on, code) in self.flags().into_iter().zip(['l', 'o', 'n', 'm', 'k']) {
            if on {
                out.push(SECTION);
                out.push(code);
            }
        }
        out
    }

    /// Applies one code to the style, as `StringDecomposer` does: a colour
    /// starts over, a format adds, `r` resets. Anything else changes nothing.
    fn apply_code(&mut self, code: char) {
        match code.to_ascii_lowercase() {
            c @ ('0'..='9' | 'a'..='f') => {
                *self = Self {
                    color: Some(c),
                    ..Self::default()
                }
            }
            'l' => self.bold = true,
            'o' => self.italic = true,
            'n' => self.underline = true,
            'm' => self.strike = true,
            'k' => self.obfuscated = true,
            'r' => *self = Self::default(),
            _ => {}
        }
    }
}

/// Whether `code` is a character a `§` may be followed by.
pub fn is_code(code: char) -> bool {
    matches!(code.to_ascii_lowercase(), '0'..='9' | 'a'..='f' | 'k'..='o' | 'r')
}

/// A change the toolbar makes to the selected text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Underline,
    Strike,
    Obfuscated,
    Color(char),
    Reset,
}

/// One visible character, with the bytes it sits at in the source.
struct Glyph {
    ch: char,
    style: Style,
    /// Byte range of the character itself, after any codes before it.
    start: usize,
    end: usize,
}

fn parse(text: &str) -> Vec<Glyph> {
    let mut out = Vec::new();
    let mut style = Style::default();
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        if ch == SECTION {
            if let Some((_, code)) = chars.next() {
                style.apply_code(code);
            }
            continue;
        }
        out.push(Glyph {
            ch,
            style,
            start: at,
            end: at + ch.len_utf8(),
        });
    }
    out
}

/// A page of spans (a written book's, with its colours and formats) as text
/// with `§` codes. Colours that are not one of the 16 are dropped, and so is
/// `base`, the colour the page is drawn in anyway.
pub fn from_spans(spans: &[TextSpan], base: [f32; 4]) -> String {
    let mut glyphs: Vec<(char, Style)> = Vec::new();
    for span in spans {
        let color = if span.color == base {
            None
        } else {
            COLORS
                .into_iter()
                .find(|&c| legacy_rgb(c).map(common::rgb) == Some(span.color))
        };
        for g in parse(&span.text) {
            let mut style = g.style;
            style.color = style.color.or(color);
            style.bold |= span.bold;
            style.italic |= span.italic;
            style.underline |= span.underline;
            style.strike |= span.strikethrough;
            style.obfuscated |= span.obfuscated;
            glyphs.push((g.ch, style));
        }
    }
    write(&glyphs).0
}

/// A width function for wrapping `text`. Wrapping measures pieces of a page
/// without the codes before them, so a page that has bold anywhere is
/// measured as bold throughout: lines break a little early rather than run
/// off the page.
pub fn wrap_width<'a>(width: &'a dyn Fn(&str) -> f32, text: &str) -> impl Fn(&str) -> f32 + 'a {
    let bold = text.to_ascii_lowercase().contains("\u{a7}l");
    move |s: &str| {
        if bold {
            width(&format!("{SECTION}l{s}"))
        } else {
            width(s)
        }
    }
}

/// The text with `§` codes removed.
pub fn strip(text: &str) -> String {
    parse(text).iter().map(|g| g.ch).collect()
}

/// The style in force at byte `at`.
pub fn style_at(text: &str, at: usize) -> Style {
    let mut style = Style::default();
    let mut chars = text.char_indices();
    while let Some((i, ch)) = chars.next() {
        if i >= at {
            break;
        }
        if ch == SECTION
            && let Some((_, code)) = chars.next()
        {
            style.apply_code(code);
        }
    }
    style
}

/// The codes that put a line starting at byte `at` back in the style it
/// continues, so it can be drawn on its own.
pub fn prefix_at(text: &str, at: usize) -> String {
    style_at(text, at).codes()
}

/// Writes styled characters back as text, with a code only where the style
/// changes.
fn write(glyphs: &[(char, Style)]) -> (String, Vec<(usize, usize)>) {
    let mut out = String::new();
    let mut spans = Vec::with_capacity(glyphs.len());
    let mut now = Style::default();
    for &(ch, style) in glyphs {
        if style != now {
            let only_added = style.color == now.color
                && now
                    .flags()
                    .into_iter()
                    .zip(style.flags())
                    .all(|(was, is)| !was || is);
            if only_added {
                for ((was, is), code) in now
                    .flags()
                    .into_iter()
                    .zip(style.flags())
                    .zip(['l', 'o', 'n', 'm', 'k'])
                {
                    if is && !was {
                        out.push(SECTION);
                        out.push(code);
                    }
                }
            } else {
                // A colour code resets the formats, so the colour change is
                // its own reset; anything else needs `§r` first.
                if style.color.is_none() || (style.color == now.color) {
                    out.push(SECTION);
                    out.push('r');
                }
                out.push_str(&style.codes());
            }
            now = style;
        }
        let start = out.len();
        out.push(ch);
        spans.push((start, out.len()));
    }
    (out, spans)
}

/// Applies `format` to the bytes `start..end` of `text`. A style the whole
/// range already has is switched off; otherwise it is switched on. Returns
/// the new text and the same range in it, or `None` for an empty range.
pub fn apply(
    text: &str,
    start: usize,
    end: usize,
    format: Format,
) -> Option<(String, usize, usize)> {
    let glyphs = parse(text);
    let first = glyphs.iter().position(|g| g.start >= start)?;
    let last = glyphs.iter().rposition(|g| g.end <= end)?;
    if last < first {
        return None;
    }
    let range = first..=last;
    let all = |get: fn(&Style) -> bool| glyphs[range.clone()].iter().all(|g| get(&g.style));
    let mut styled: Vec<(char, Style)> = glyphs.iter().map(|g| (g.ch, g.style)).collect();
    for (i, (_, style)) in styled.iter_mut().enumerate() {
        if !range.contains(&i) {
            continue;
        }
        match format {
            Format::Bold => style.bold = !all(|s| s.bold),
            Format::Italic => style.italic = !all(|s| s.italic),
            Format::Underline => style.underline = !all(|s| s.underline),
            Format::Strike => style.strike = !all(|s| s.strike),
            Format::Obfuscated => style.obfuscated = !all(|s| s.obfuscated),
            Format::Color(c) => style.color = Some(c),
            Format::Reset => *style = Style::default(),
        }
    }
    let (out, spans) = write(&styled);
    Some((out, spans[first].0, spans[last].1))
}

/// Whether every character in `start..end` has the style `format` names,
/// for lighting the toolbar's buttons.
pub fn has_format(text: &str, start: usize, end: usize, format: Format) -> bool {
    let glyphs = parse(text);
    let mut any = false;
    for g in glyphs.iter().filter(|g| g.start >= start && g.end <= end) {
        any = true;
        let on = match format {
            Format::Bold => g.style.bold,
            Format::Italic => g.style.italic,
            Format::Underline => g.style.underline,
            Format::Strike => g.style.strike,
            Format::Obfuscated => g.style.obfuscated,
            Format::Color(c) => g.style.color == Some(c),
            Format::Reset => false,
        };
        if !on {
            return false;
        }
    }
    any && !matches!(format, Format::Reset)
}

/// Removes codes that cannot work (a `§` with no valid code after it),
/// moving the positions in `marks` to match, and moves any that sit between
/// a `§` and its code out of it: `forward` picks after rather than before.
pub fn tidy(text: &str, marks: &mut [usize], forward: bool) -> String {
    let mut out = String::with_capacity(text.len());
    // The new offset of each old byte offset.
    let mut map = vec![0usize; text.len() + 1];
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        for k in 0..ch.len_utf8() {
            map[at + k] = out.len();
        }
        if ch != SECTION {
            out.push(ch);
            continue;
        }
        // A stray section sign is dropped; the next character takes its place.
        if let Some(&(code_at, code)) = chars.peek()
            && is_code(code)
        {
            chars.next();
            let after = out.len() + SECTION.len_utf8() + code.len_utf8();
            for k in 0..code.len_utf8() {
                map[code_at + k] = if forward { after } else { out.len() };
            }
            out.push(SECTION);
            out.push(code);
        }
    }
    map[text.len()] = out.len();
    for mark in marks {
        *mark = map[(*mark).min(text.len())];
    }
    out
}

/// The word around byte `at`, for a double click: the run of characters that
/// are not whitespace, codes included.
pub fn word_range(text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let mut start = at;
    while let Some(c) = text[..start].chars().next_back() {
        if c.is_whitespace() {
            break;
        }
        start -= c.len_utf8();
    }
    let mut end = at;
    while let Some(c) = text[end..].chars().next() {
        if c.is_whitespace() {
            break;
        }
        end += c.len_utf8();
    }
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_become_codes() {
        let base = common::rgb(0);
        let mut bold = TextSpan::new("hi ".into(), common::rgb(0xff5555));
        bold.bold = true;
        let plain = TextSpan::new("there".into(), base);
        assert_eq!(
            from_spans(&[bold, plain], base),
            "\u{a7}c\u{a7}lhi \u{a7}rthere"
        );
    }

    #[test]
    fn strips_and_reads_styles() {
        assert_eq!(strip("a§lb§rc§zd§"), "abcd");
        assert!(style_at("a§lb", 4).bold);
        assert_eq!(style_at("§cab", 3).color, Some('c'));
        // A colour clears the formats before it.
        assert!(!style_at("§l§cab", 6).bold);
        assert_eq!(prefix_at("§c§lab\ncd", 7), "§c§l");
    }

    #[test]
    fn bold_on_a_selection_and_back_off() {
        let (text, s, e) = apply("hello world", 6, 11, Format::Bold).expect("range");
        assert_eq!(text, "hello §lworld");
        assert_eq!(&text[s..e], "world");
        let (text, _, _) = apply(&text, s, e, Format::Bold).expect("range");
        assert_eq!(text, "hello world");
    }

    #[test]
    fn text_after_the_range_keeps_its_style() {
        // Italic the start of a bold run.
        let (text, s, e) = apply("\u{a7}lab cd", 3, 5, Format::Italic).expect("range");
        assert_eq!(strip(&text), "ab cd");
        assert_eq!(&text[s..e], "ab");
        let glyphs = parse(&text);
        assert!(glyphs[0].style.bold && glyphs[0].style.italic);
        assert!(glyphs[2].style.bold && !glyphs[2].style.italic);
        // Colouring one word in the middle restores the (default) rest.
        let (text, _, _) = apply("one two three", 4, 7, Format::Color('c')).expect("range");
        assert_eq!(text, "one \u{a7}ctwo\u{a7}r three");
    }

    #[test]
    fn a_colour_drops_the_formats_the_way_vanilla_reads_it() {
        let (text, _, _) = apply("§lbold", 0, 7, Format::Color('a')).expect("range");
        let reread = parse(&text);
        assert!(
            reread
                .iter()
                .all(|g| g.style.color == Some('a') && g.style.bold)
        );
    }

    #[test]
    fn reset_clears_a_range() {
        let (text, _, _) = apply("§c§lred", 0, 9, Format::Reset).expect("range");
        assert_eq!(text, "red");
        assert!(apply("abc", 1, 1, Format::Bold).is_none());
    }

    #[test]
    fn toolbar_buttons_light_up_for_a_fully_styled_range() {
        assert!(has_format("§lab", 0, 5, Format::Bold));
        assert!(!has_format("§lab§r c", 0, 9, Format::Bold));
        assert!(!has_format("ab", 0, 2, Format::Bold));
    }

    #[test]
    fn tidy_drops_a_stray_section_sign_and_moves_marks() {
        let mut marks = [3usize, 4];
        let text = tidy("a\u{a7} b\u{a7}lc", &mut marks, true);
        assert_eq!(text, "a b\u{a7}lc");
        assert_eq!(marks, [1, 2]);
        // A mark between a section sign and its code moves out of it.
        let mut marks = [3usize];
        let text = tidy("a\u{a7}lb", &mut marks, false);
        assert_eq!((text.as_str(), marks[0]), ("a\u{a7}lb", 1));
        let mut marks = [3usize];
        tidy("a\u{a7}lb", &mut marks, true);
        assert_eq!(marks[0], 4);
    }

    #[test]
    fn a_word_is_whitespace_to_whitespace() {
        assert_eq!(word_range("ab cd ef", 4), (3, 5));
        assert_eq!(word_range("ab cd", 0), (0, 2));
        assert_eq!(word_range("ab cd", 5), (3, 5));
    }
}
