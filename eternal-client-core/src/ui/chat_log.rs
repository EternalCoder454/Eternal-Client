//! Eternal: chat lines for the game log, with their colours and styles kept
//! as legacy `§` codes (`§x§R§R§G§G§B§B` for colours outside the 16), so
//! the launcher's log view can draw them as the chat did.

use super::text::TextSpan;

const NAMED: [(char, u32); 16] = [
    ('0', 0x000000),
    ('1', 0x0000AA),
    ('2', 0x00AA00),
    ('3', 0x00AAAA),
    ('4', 0xAA0000),
    ('5', 0xAA00AA),
    ('6', 0xFFAA00),
    ('7', 0xAAAAAA),
    ('8', 0x555555),
    ('9', 0x5555FF),
    ('a', 0x55FF55),
    ('b', 0x55FFFF),
    ('c', 0xFF5555),
    ('d', 0xFF55FF),
    ('e', 0xFFFF55),
    ('f', 0xFFFFFF),
];

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Style {
    rgb: u32,
    bold: bool,
    italic: bool,
    strikethrough: bool,
    underline: bool,
    obfuscated: bool,
}

fn style_of(span: &TextSpan) -> Style {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    Style {
        rgb: (c(span.color[0]) << 16) | (c(span.color[1]) << 8) | c(span.color[2]),
        bold: span.bold,
        italic: span.italic,
        strikethrough: span.strikethrough,
        underline: span.underline,
        obfuscated: span.obfuscated,
    }
}

fn push_colour(out: &mut String, rgb: u32) {
    if let Some((code, _)) = NAMED.iter().find(|(_, v)| *v == rgb) {
        out.push('§');
        out.push(*code);
        return;
    }
    out.push_str("§x");
    for digit in format!("{rgb:06x}").chars() {
        out.push('§');
        out.push(digit);
    }
}

/// The spans' text with `§` codes wherever the style changes. Plain white
/// text gets none, so a line with no colours logs as before.
pub fn legacy_text(spans: &[TextSpan]) -> String {
    let plain = Style {
        rgb: 0xFFFFFF,
        ..Style::default()
    };
    let mut out = String::new();
    let mut current = plain;
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        let style = style_of(span);
        if style != current {
            if current != plain {
                out.push_str("§r");
            }
            // After `§r` the colour is white again.
            if style.rgb != 0xFFFFFF {
                push_colour(&mut out, style.rgb);
            }
            for (on, code) in [
                (style.obfuscated, 'k'),
                (style.bold, 'l'),
                (style.strikethrough, 'm'),
                (style.underline, 'n'),
                (style.italic, 'o'),
            ] {
                if on {
                    out.push('§');
                    out.push(code);
                }
            }
            current = style;
        }
        out.push_str(&span.text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, rgb: u32, bold: bool) -> TextSpan {
        let f = |s: u32| ((rgb >> s) & 0xff) as f32 / 255.0;
        let mut span = TextSpan::new(text.into(), [f(16), f(8), f(0), 1.0]);
        span.bold = bold;
        span
    }

    #[test]
    fn named_hex_and_styles_become_codes() {
        let spans = [
            span("[VIP] ", 0x55FF55, false),
            span("Name", 0x123456, true),
            span(": hi", 0xFFFFFF, false),
        ];
        assert_eq!(legacy_text(&spans), "§a[VIP] §r§x§1§2§3§4§5§6§lName§r: hi");
    }

    #[test]
    fn plain_white_text_is_unchanged() {
        assert_eq!(legacy_text(&[span("hello", 0xFFFFFF, false)]), "hello");
    }
}
