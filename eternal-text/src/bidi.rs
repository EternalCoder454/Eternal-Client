//! Eternal: right-to-left text, as vanilla's `ClientLanguage.getVisualOrder`
//! draws it: Arabic letters joined into their presentation forms (ICU's
//! `ArabicShaping.LETTERS_SHAPE`, lam-alef ligatures included), then each
//! line reordered by the Unicode bidirectional algorithm, its direction
//! taken from its first strong character, with brackets mirrored in
//! right-to-left runs.
//!
//! Text with no right-to-left character is left alone; that check is the
//! only cost for the rest.

use unicode_bidi::BidiInfo;

use crate::text_span::TextSpan;

/// Whether `ch` is in a right-to-left script's blocks (Hebrew, Arabic,
/// Syriac, Thaana, N'Ko and their presentation forms).
pub fn is_rtl(ch: char) -> bool {
    matches!(ch as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

/// Whether any span has right-to-left text.
pub fn has_rtl(spans: &[TextSpan]) -> bool {
    spans.iter().any(|span| span.text.chars().any(is_rtl))
}

/// How an Arabic letter joins its neighbours.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Joining {
    /// Doesn't join.
    None,
    /// Joins only the letter before it (in logical order).
    Right,
    /// Joins both sides.
    Dual,
    /// Tatweel: joins both sides, has no forms of its own.
    Causing,
    /// Marks (harakat): skipped when looking for neighbours.
    Transparent,
}

/// A letter's joining and its presentation forms: isolated, final, initial,
/// medial (right-joining letters have only the first two).
fn forms(ch: char) -> (Joining, [u32; 4]) {
    let c = ch as u32;
    let right = |base: u32| (Joining::Right, [base, base + 1, 0, 0]);
    let dual = |base: u32| (Joining::Dual, [base, base + 1, base + 2, base + 3]);
    match c {
        0x0621 => (Joining::None, [0xFE80, 0, 0, 0]),
        0x0622 => right(0xFE81),
        0x0623 => right(0xFE83),
        0x0624 => right(0xFE85),
        0x0625 => right(0xFE87),
        0x0626 => dual(0xFE89),
        0x0627 => right(0xFE8D),
        0x0628 => dual(0xFE8F),
        0x0629 => right(0xFE93),
        0x062A..=0x062E => dual(0xFE95 + (c - 0x062A) * 4),
        0x062F..=0x0632 => right(0xFEA9 + (c - 0x062F) * 2),
        0x0633..=0x063A => dual(0xFEB1 + (c - 0x0633) * 4),
        0x0640 => (Joining::Causing, [0x0640; 4]),
        0x0641..=0x0647 => dual(0xFED1 + (c - 0x0641) * 4),
        0x0648 => right(0xFEED),
        0x0649 => right(0xFEEF),
        0x064A => dual(0xFEF1),
        0x064B..=0x065F | 0x0670 => (Joining::Transparent, [c; 4]),
        // Persian and Urdu letters, from Presentation Forms-A.
        0x067E => dual(0xFB56),
        0x0686 => dual(0xFB7A),
        0x0698 => right(0xFB8A),
        0x06A9 => dual(0xFB8E),
        0x06AF => dual(0xFB92),
        0x06CC => dual(0xFBFC),
        _ => (Joining::None, [c, 0, 0, 0]),
    }
}

/// Lam followed by an alef: their ligature, isolated then final.
fn lam_alef(alef: char) -> Option<[u32; 2]> {
    Some(match alef as u32 {
        0x0622 => [0xFEF5, 0xFEF6],
        0x0623 => [0xFEF7, 0xFEF8],
        0x0625 => [0xFEF9, 0xFEFA],
        0x0627 => [0xFEFB, 0xFEFC],
        _ => return None,
    })
}

fn joins_forward(j: Joining) -> bool {
    matches!(j, Joining::Dual | Joining::Causing)
}

fn joins_back(j: Joining) -> bool {
    matches!(j, Joining::Dual | Joining::Right | Joining::Causing)
}

/// Arabic letters in `chars` (logical order, each with its span) replaced by
/// their joined forms.
fn shape(chars: &[(char, usize)]) -> Vec<(char, usize)> {
    let joining: Vec<Joining> = chars.iter().map(|&(ch, _)| forms(ch).0).collect();
    let neighbour = |from: usize, step: isize| -> Joining {
        let mut i = from as isize + step;
        while i >= 0 && (i as usize) < chars.len() {
            let j = joining[i as usize];
            if j != Joining::Transparent {
                return j;
            }
            i += step;
        }
        Joining::None
    };
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let (ch, span) = chars[i];
        let (join, table) = forms(ch);
        if !matches!(join, Joining::Dual | Joining::Right) {
            out.push((ch, span));
            i += 1;
            continue;
        }
        let before = joins_forward(neighbour(i, -1));
        // Lam then alef (no marks between): one ligature, joined to what
        // comes before only.
        if ch == '\u{0644}'
            && let Some(&(alef, _)) = chars.get(i + 1)
            && let Some(ligature) = lam_alef(alef)
        {
            let form = ligature[usize::from(before)];
            out.push((char::from_u32(form).unwrap_or(ch), span));
            i += 2;
            continue;
        }
        let after = join == Joining::Dual && joins_back(neighbour(i, 1));
        let form = match (before, after) {
            (false, false) => table[0],
            (true, false) => table[1],
            (false, true) => table[2],
            (true, true) => table[3],
        };
        out.push((char::from_u32(form).unwrap_or(ch), span));
        i += 1;
    }
    out
}

/// `ch` as a right-to-left run draws it.
fn mirrored(ch: char) -> char {
    match ch {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        _ => ch,
    }
}

/// `spans` in the order they're drawn, left to right, with Arabic joined.
/// Each character keeps its span's style.
pub fn visual_spans(spans: &[TextSpan]) -> Vec<TextSpan> {
    let logical: Vec<(char, usize)> = spans
        .iter()
        .enumerate()
        .flat_map(|(i, span)| span.text.chars().map(move |ch| (ch, i)))
        .collect();
    let shaped = shape(&logical);
    let text: String = shaped.iter().map(|&(ch, _)| ch).collect();
    // The span of each byte of `text`, for the runs' byte ranges.
    let mut byte_span = Vec::with_capacity(text.len());
    for &(ch, span) in &shaped {
        byte_span.extend(std::iter::repeat_n(span, ch.len_utf8()));
    }
    let info = BidiInfo::new(&text, None);
    let mut visual: Vec<(char, usize)> = Vec::with_capacity(shaped.len());
    for paragraph in &info.paragraphs {
        let line = paragraph.range.clone();
        let (levels, runs) = info.visual_runs(paragraph, line);
        for run in runs {
            let rtl = levels[run.start].is_rtl();
            let mut chars: Vec<(char, usize)> = text[run.clone()]
                .char_indices()
                .map(|(offset, ch)| (ch, byte_span[run.start + offset]))
                .collect();
            if rtl {
                chars.reverse();
                for (ch, _) in &mut chars {
                    *ch = mirrored(*ch);
                }
            }
            visual.extend(chars);
        }
    }
    let mut out: Vec<TextSpan> = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for (ch, span) in visual {
        match &mut current {
            Some((at, text)) if *at == span => text.push(ch),
            _ => {
                if let Some((at, text)) = current.take() {
                    out.push(spans[at].with_text(text));
                }
                current = Some((span, ch.to_string()));
            }
        }
    }
    if let Some((at, text)) = current {
        out.push(spans[at].with_text(text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Vec<TextSpan> {
        vec![TextSpan::new(text.to_owned(), [1.0; 4])]
    }

    fn drawn(text: &str) -> String {
        crate::text_span::span_text(&visual_spans(&plain(text)))
    }

    #[test]
    fn hebrew_is_drawn_right_to_left() {
        // "shalom": shin, lamed, vav, mem sofit.
        assert_eq!(
            drawn("\u{05E9}\u{05DC}\u{05D5}\u{05DD}"),
            "\u{05DD}\u{05D5}\u{05DC}\u{05E9}"
        );
    }

    #[test]
    fn a_hebrew_word_inside_english_flips_alone() {
        assert_eq!(
            drawn("hi \u{05D0}\u{05D1} there"),
            "hi \u{05D1}\u{05D0} there"
        );
    }

    #[test]
    fn numbers_in_right_to_left_text_stay_left_to_right() {
        assert_eq!(drawn("\u{05D0} 123"), "123 \u{05D0}");
    }

    #[test]
    fn arabic_letters_join() {
        // Beh, alef: beh initial, alef final; drawn right to left.
        assert_eq!(drawn("\u{0628}\u{0627}"), "\u{FE8E}\u{FE91}");
        // Seen, lam, alef, meem ("salam"): seen initial, lam-alef final
        // ligature, meem isolated (alef doesn't join forward).
        assert_eq!(
            drawn("\u{0633}\u{0644}\u{0627}\u{0645}"),
            "\u{FEE1}\u{FEFC}\u{FEB3}"
        );
        // Beh, beh, beh: initial, medial, final.
        assert_eq!(
            drawn("\u{0628}\u{0628}\u{0628}"),
            "\u{FE90}\u{FE92}\u{FE91}"
        );
    }

    #[test]
    fn brackets_mirror_in_right_to_left_runs() {
        assert_eq!(drawn("\u{05D0}(\u{05D1})"), "(\u{05D1})\u{05D0}");
    }

    #[test]
    fn styles_follow_their_characters() {
        let mut spans = plain("\u{05D0}");
        let mut red = TextSpan::new("\u{05D1}".to_owned(), [1.0, 0.0, 0.0, 1.0]);
        red.bold = true;
        spans.push(red);
        let out = visual_spans(&spans);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].text, "\u{05D1}");
        assert!(out[0].bold);
        assert_eq!(out[1].text, "\u{05D0}");
    }

    #[test]
    fn left_to_right_text_has_no_rtl() {
        assert!(!has_rtl(&plain("Hello, world (1)")));
    }
}
