use std::borrow::Cow;
use std::sync::Arc;

use crate::chat_component::{Component, ComponentText, KeyNames, ResolvedStyle, default_key_names};
// Eternal: the span type is in `crate::text_span` (2026-12-15 crate split).
pub use crate::text_span::{InlineObject, TextSpan, span_text, with_alpha};

/// Opaque white.
pub const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// Vanilla's font size: a glyph cell is 8 units tall.
pub const FONT_SIZE: f32 = 8.0;
/// Vanilla `AbstractContainerScreen`'s title and inventory label colour,
/// 0x404040.
pub const SLOT_LABEL_COLOR: [f32; 4] = [0.25, 0.25, 0.25, 1.0];

/// An opaque colour from `0xRRGGBB`.
pub const fn rgb(hex: u32) -> [f32; 4] {
    [
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
        1.0,
    ]
}

/// `StringSplitter.splitLines`' walk: where the line that starts the run
/// breaks. `chars` yields each item's index, character and width in order;
/// `None` means the rest fits on one line. The pair is the line's end and
/// where the next one starts, so the newline (or the space the line broke on)
/// belongs to neither.
pub fn find_line_break(
    chars: impl Iterator<Item = (usize, char, f32)>,
    max_w: f32,
) -> Option<(usize, usize)> {
    let mut width = 0.0f32;
    let mut had_non_zero = false;
    let mut last_space = None;
    for (index, ch, char_width) in chars {
        if ch == '\n' {
            return Some((index, index + 1));
        }
        if ch == ' ' {
            last_space = Some(index);
        }
        width += char_width;
        if had_non_zero && width > max_w {
            return Some(match last_space {
                // `FlatComponents.splitAt(lineBreak, 1, ...)`: the chosen
                // delimiter space is omitted from both display lines.
                Some(space) => (space, space + 1),
                // A word longer than the line breaks mid-word.
                None => (index, index),
            });
        }
        had_non_zero |= char_width != 0.0;
    }
    None
}

/// Vanilla `Font.split` for unstyled text: `text` broken into lines no wider
/// than `max_w`, with `char_width` measuring each character.
pub fn wrap_plain(text: &str, max_w: f32, char_width: impl Fn(char) -> f32) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut lines = Vec::new();
    let mut start = 0;
    loop {
        let widths = chars[start..]
            .iter()
            .enumerate()
            .map(|(offset, &ch)| (start + offset, ch, char_width(ch)));
        match find_line_break(widths, max_w) {
            Some((end, next)) => {
                lines.push(chars[start..end].iter().collect());
                start = next;
            }
            None => {
                lines.push(chars[start..].iter().collect());
                return lines;
            }
        }
    }
}

/// Flatten a native component into styled spans, keeping each run's resolved
/// style.
pub fn format_component_spans(component: &Component, base_color: [f32; 4]) -> Vec<TextSpan> {
    format_component_spans_with_parent(component, &ResolvedStyle::default(), base_color)
}

/// Flatten a component using the app's current effective key bindings.
pub fn format_component_spans_with_bindings(
    component: &Component,
    base_color: [f32; 4],
    bindings: &dyn KeyNames,
) -> Vec<TextSpan> {
    format_component_spans_with_parent_and_bindings(
        component,
        &ResolvedStyle::default(),
        base_color,
        bindings,
    )
}

/// [`format_component_spans`] under an inherited parent style, which the
/// component's own explicit style overrides (vanilla appending it to a styled
/// parent).
pub fn format_component_spans_with_parent(
    component: &Component,
    parent: &ResolvedStyle,
    base_color: [f32; 4],
) -> Vec<TextSpan> {
    format_component_spans_with_parent_and_bindings(
        component,
        parent,
        base_color,
        default_key_names(),
    )
}

/// Styled traversal with both an inherited style and current input bindings.
pub fn format_component_spans_with_parent_and_bindings(
    component: &Component,
    parent: &ResolvedStyle,
    base_color: [f32; 4],
    bindings: &dyn KeyNames,
) -> Vec<TextSpan> {
    let mut spans = Vec::new();
    component.visit_text_with_bindings(parent, bindings, &mut |text, style| {
        let color = style.color.map(rgb24).unwrap_or(base_color);
        spans.push(TextSpan {
            text: text.to_owned(),
            color,
            bold: style.bold,
            italic: style.italic,
            strikethrough: style.strikethrough,
            underline: style.underlined,
            obfuscated: style.obfuscated,
            shadow_color: style.shadow_color.map(argb32),
            font: style
                .font
                .as_ref()
                .and_then(serde_json::Value::as_str)
                .map(font_id),
            inline_object: style.inline_object.as_ref().and_then(parse_inline_object),
            component_style: Some(Arc::new(style.clone())),
        });
    });
    spans
}

/// A text component sent as JSON (a server's MOTD, a login kick); empty when
/// it isn't one.
pub fn component_from_json(json: &serde_json::Value) -> Component {
    Component::from_value(json).unwrap_or_else(|_| Component::text(""))
}

fn parse_inline_object(value: &serde_json::Value) -> Option<InlineObject> {
    let map = value.as_object()?;
    // Vanilla `ObjectInfos` keys the discriminator by plain name; the fuzzy
    // form omits it.
    let kind = map.get("object").and_then(serde_json::Value::as_str);
    if kind == Some("atlas") || kind.is_none() && map.contains_key("sprite") {
        let sprite = map.get("sprite")?.as_str()?.to_owned();
        let atlas = map
            .get("atlas")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("minecraft:blocks")
            .to_owned();
        return Some(InlineObject::AtlasSprite { atlas, sprite });
    }
    if kind == Some("player") || kind.is_none() && map.contains_key("player") {
        let player = map.get("player")?;
        let (uuid, name, textures) = parse_player_profile(player);
        return Some(InlineObject::Player {
            uuid,
            name,
            textures,
            hat: map
                .get("hat")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true),
        });
    }
    None
}

fn parse_player_profile(
    value: &serde_json::Value,
) -> (Option<uuid::Uuid>, Option<String>, Option<String>) {
    if let Some(name) = value.as_str() {
        return (None, Some(name.to_owned()), None);
    }
    let Some(map) = value.as_object() else {
        return (None, None, None);
    };
    let uuid = map.get("id").and_then(parse_uuid_value);
    let name = map
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let textures = map.get("properties").and_then(find_textures_property);
    (uuid, name, textures)
}

/// Vanilla `UUIDUtil.LENIENT_CODEC`: a four-int array or a UUID string.
pub fn parse_uuid_value(value: &serde_json::Value) -> Option<uuid::Uuid> {
    if let Some(value) = value.as_str() {
        return uuid::Uuid::parse_str(value).ok();
    }
    let values = value.as_array()?;
    if values.len() != 4 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (chunk, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(values) {
        let value = value.as_i64()? as i32;
        chunk.copy_from_slice(&value.to_be_bytes());
    }
    Some(uuid::Uuid::from_bytes(bytes))
}

fn find_textures_property(value: &serde_json::Value) -> Option<String> {
    if let Some(map) = value.as_object()
        && let Some(value) = map.get("textures")
    {
        if let Some(value) = value.as_str() {
            return Some(value.to_owned());
        }
        if let Some(array) = value.as_array() {
            return array.iter().find_map(|entry| {
                entry
                    .get("value")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| entry.as_str().map(str::to_owned))
            });
        }
    }
    value.as_array().and_then(|entries| {
        entries.iter().find_map(|entry| {
            let map = entry.as_object()?;
            (map.get("name")?.as_str()? == "textures")
                .then(|| map.get("value")?.as_str().map(str::to_owned))
                .flatten()
        })
    })
}

/// A `Style.font` identifier with its namespace made explicit.
fn font_id(id: &str) -> String {
    let eternal_resources::assets::AssetId { namespace, path } =
        eternal_resources::assets::AssetId::parse(id);
    format!("{namespace}:{path}")
}

fn rgb24(value: u32) -> [f32; 4] {
    argb32(value | 0xff00_0000)
}

pub fn argb32(value: u32) -> [f32; 4] {
    [
        ((value >> 16) & 0xff) as f32 / 255.0,
        ((value >> 8) & 0xff) as f32 / 255.0,
        (value & 0xff) as f32 / 255.0,
        ((value >> 24) & 0xff) as f32 / 255.0,
    ]
}

/// Vanilla `ChatFormatting.PREFIX_CODE`, the section sign that starts a
/// legacy formatting code.
pub const PREFIX_CODE: char = '\u{00a7}';

fn legacy_color(code: char) -> Option<[f32; 4]> {
    legacy_rgb(code).map(rgb)
}

/// The color of legacy formatting code `code` (`ChatFormatting`'s `0`-`f`).
pub fn legacy_rgb(code: char) -> Option<u32> {
    Some(match code.to_ascii_lowercase() {
        '0' => 0x000000,
        '1' => 0x0000aa,
        '2' => 0x00aa00,
        '3' => 0x00aaaa,
        '4' => 0xaa0000,
        '5' => 0xaa00aa,
        '6' => 0xffaa00,
        '7' => 0xaaaaaa,
        '8' => 0x555555,
        '9' => 0x5555ff,
        'a' => 0x55ff55,
        'b' => 0x55ffff,
        'c' => 0xff5555,
        'd' => 0xff55ff,
        'e' => 0xffff55,
        'f' => 0xffffff,
        _ => return None,
    })
}

/// Vanilla `ChatFormatting.stripFormatting`: drops `§` codes.
pub fn strip_formatting(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '§'
            && chars.peek().is_some_and(
                |code| matches!(code.to_ascii_lowercase(), '0'..='9' | 'a'..='f' | 'k'..='o' | 'r'),
            )
        {
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// The spans as vanilla's `Font` draws them: legacy codes are decomposed in
/// every string it renders, not only chat. Borrows when there are none.
///
/// Eternal: right-to-left text comes out in drawing order, Arabic joined
/// ([`crate::bidi`]), as vanilla's `Font` gets it from `getVisualOrder`.
pub fn font_spans(spans: &[TextSpan]) -> Cow<'_, [TextSpan]> {
    let spans = if spans.iter().any(|span| span.text.contains(PREFIX_CODE)) {
        Cow::Owned(legacy_format_spans(spans, true))
    } else {
        Cow::Borrowed(spans)
    };
    if crate::bidi::has_rtl(&spans) {
        Cow::Owned(crate::bidi::visual_spans(&spans))
    } else {
        spans
    }
}

/// Vanilla `StringDecomposer.iterateFormatted` over each span: legacy codes
/// never carry into the next span, whose own style is both the current and
/// the reset style.
pub fn legacy_format_spans(spans: &[TextSpan], colors_enabled: bool) -> Vec<TextSpan> {
    let mut out = Vec::new();
    for base in spans {
        let mut current = base.with_text(String::new());
        let mut buffer = String::new();
        let flush = |out: &mut Vec<TextSpan>, current: &TextSpan, buffer: &mut String| {
            if !buffer.is_empty() {
                out.push(current.with_text(std::mem::take(buffer)));
            }
        };

        let mut chars = base.text.chars();
        while let Some(ch) = chars.next() {
            if ch != PREFIX_CODE {
                buffer.push(ch);
                continue;
            }
            let Some(code) = chars.next() else {
                // A trailing section sign ends the iteration, unemitted.
                break;
            };
            let lower = code.to_ascii_lowercase();
            let recognized =
                legacy_color(lower).is_some() || matches!(lower, 'k' | 'l' | 'm' | 'n' | 'o' | 'r');
            if !recognized {
                // StringDecomposer consumes even an unknown code pair.
                continue;
            }
            flush(&mut out, &current, &mut buffer);
            if !colors_enabled {
                // Chat Colors off strips the code but keeps the base style.
                continue;
            }
            if let Some(color) = legacy_color(lower) {
                current.color = color;
                current.bold = false;
                current.italic = false;
                current.strikethrough = false;
                current.underline = false;
                current.obfuscated = false;
                continue;
            }
            match lower {
                'k' => current.obfuscated = true,
                'l' => current.bold = true,
                'm' => current.strikethrough = true,
                'n' => current.underline = true,
                'o' => current.italic = true,
                'r' => current = base.with_text(String::new()),
                _ => unreachable!(),
            }
        }
        flush(&mut out, &current, &mut buffer);
    }
    out
}

/// Word-wraps styled spans to `max_w` gui-space units like vanilla
/// `Font.split`: `width0` measures styled runs at gui-scale 1, so fonts, bold
/// and inline objects count as in `StringSplitter`. Returns one
/// `Vec<TextSpan>` per display line.
pub fn wrap_spans(
    spans: &[TextSpan],
    max_w: f32,
    width0: &dyn Fn(&[TextSpan]) -> f32,
) -> Vec<Vec<TextSpan>> {
    // Per-character styles: vanilla `StringSplitter` keeps styled spaces in
    // place and drops only the space chosen as a line break.
    let mut chars: StyledLine = Vec::new();
    for s in spans {
        let style = CharStyle(s.with_text(String::new()));
        chars.extend(s.text.chars().map(|ch| (ch, style.clone())));
    }
    if chars.is_empty() {
        return vec![Vec::new()];
    }

    let mut lines: Vec<StyledLine> = Vec::new();
    let mut start = 0usize;
    while start < chars.len() {
        // Each character is measured with its own style, as the splitter's
        // sink does.
        let widths = chars[start..]
            .iter()
            .enumerate()
            .map(|(offset, (ch, style))| {
                (
                    start + offset,
                    *ch,
                    width0(&merge_chars(&[(*ch, style.clone())])),
                )
            });
        match find_line_break(widths, max_w) {
            Some((end, next)) => {
                lines.push(chars[start..end].to_vec());
                start = next;
            }
            None => {
                lines.push(chars[start..].to_vec());
                break;
            }
        }
    }

    lines.iter().map(|line| merge_chars(line)).collect()
}

/// Vanilla `ComponentRenderUtils.clipText`: the longest prefix whose width
/// fits `max_w` less the ellipsis (`Font.substrByWidth`), then an unstyled
/// "...". Widths are gui units, measured by `width0` as in [`wrap_spans`].
pub fn clip_spans(
    spans: &[TextSpan],
    max_w: f32,
    width0: &dyn Fn(&[TextSpan]) -> f32,
) -> Vec<TextSpan> {
    let ellipsis = TextSpan::new("...".to_owned(), WHITE);
    let mut remaining = max_w - width0(std::slice::from_ref(&ellipsis));
    let mut out = Vec::new();
    'spans: for span in spans {
        for (i, ch) in span.text.char_indices() {
            remaining -= width0(&[span.with_text(ch.to_string())]);
            if remaining < 0.0 {
                if i > 0 {
                    out.push(span.with_text(span.text[..i].to_owned()));
                }
                break 'spans;
            }
        }
        out.push(span.clone());
    }
    out.push(ellipsis);
    out
}

/// A span's formatting, carried per character with its text left empty.
#[derive(Clone, PartialEq)]
struct CharStyle(TextSpan);

type StyledLine = Vec<(char, CharStyle)>;

/// Coalesce a run of styled characters into `TextSpan`s, merging neighbours
/// that share the same style.
fn merge_chars(chars: &[(char, CharStyle)]) -> Vec<TextSpan> {
    let mut spans: Vec<TextSpan> = Vec::new();
    let mut last_style: Option<CharStyle> = None;
    for (ch, st) in chars {
        if last_style.as_ref() == Some(st) {
            spans.last_mut().unwrap().text.push(*ch);
        } else {
            spans.push(st.0.with_text(ch.to_string()));
            last_style = Some(st.clone());
        }
    }
    spans
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::chat_component::{ClickEvent, HoverEvent};

    #[test]
    fn plain_text_wraps_at_spaces_and_splits_overlong_words() {
        let wrap = |text: &str| wrap_plain(text, 5.0, |_| 1.0);
        assert_eq!(wrap("ab cd efg"), ["ab cd", "efg"]);
        assert_eq!(wrap("abcdefgh"), ["abcde", "fgh"]);
        assert_eq!(
            wrap(
                "one
two"
            ),
            ["one", "two"]
        );
    }

    #[test]
    fn head_atlas_keys_carry_the_whole_profile() {
        let uuid = uuid::Uuid::from_u128(1);
        let head = |textures: Option<&str>, hat: bool| {
            InlineObject::Player {
                uuid: Some(uuid),
                name: Some("Alex".to_owned()),
                textures: textures.map(str::to_owned),
                hat,
            }
            .atlas_key()
        };
        // The same id with different textures is a different glyph, and the
        // two layers of one profile are different keys.
        assert_ne!(head(Some("one"), true), head(Some("two"), true));
        assert_ne!(head(Some("one"), true), head(Some("one"), false));
        assert_eq!(head(Some("one"), true), head(Some("one"), true));
        assert_ne!(head(None, true), head(Some("one"), true));
        // A nameless, idless head still has a key.
        assert!(
            InlineObject::Player {
                uuid: None,
                name: None,
                textures: None,
                hat: true,
            }
            .atlas_key()
            .starts_with("player:")
        );
    }

    #[test]
    fn native_object_span_keeps_special_glyph_metadata() {
        let component = Component::from_value(&serde_json::json!({
            "object": "atlas",
            "atlas": "minecraft:blocks",
            "sprite": "minecraft:block/stone"
        }))
        .unwrap();
        let spans = format_component_spans(&component, [1.0; 4]);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "\u{fffc}");
        assert_eq!(
            spans[0].inline_object,
            Some(InlineObject::AtlasSprite {
                atlas: "minecraft:blocks".into(),
                sprite: "minecraft:block/stone".into(),
            })
        );
    }

    #[test]
    fn native_player_object_accepts_int_array_uuid_and_hat_flag() {
        let component = Component::from_value(&serde_json::json!({
            "object": "player",
            "player": {
                "id": [0x00112233_i64, 0x44556677, -2003195205, -857870593],
                "name": "Alex"
            },
            "hat": false
        }))
        .unwrap();
        let spans = format_component_spans(&component, [1.0; 4]);
        let Some(InlineObject::Player {
            uuid, name, hat, ..
        }) = &spans[0].inline_object
        else {
            panic!("expected player inline object");
        };
        assert_eq!(name.as_deref(), Some("Alex"));
        assert!(!hat);
        assert_eq!(
            uuid.map(|uuid| uuid.to_string()),
            Some("00112233-4455-6677-8899-aabbccddeeff".into())
        );
    }

    #[test]
    fn namespaced_object_discriminator_is_rejected() {
        let component = Component::from_value(&serde_json::json!({
            "object": "minecraft:atlas",
            "sprite": "minecraft:block/stone"
        }))
        .unwrap();
        assert_eq!(
            format_component_spans(&component, [1.0; 4])[0].inline_object,
            None
        );
    }

    #[test]
    fn json_spans_keep_obfuscated_shadow_and_font() {
        let component = component_from_json(&serde_json::json!({
            "text": "abc",
            "obfuscated": true,
            "shadow_color": 0x80ff_0000_u32,
            "font": "alt"
        }));
        let span = &format_component_spans(&component, [1.0; 4])[0];
        assert!(span.obfuscated);
        assert_eq!(span.shadow_color, Some([1.0, 0.0, 0.0, 128.0 / 255.0]));
        assert_eq!(span.font.as_deref(), Some("minecraft:alt"));
    }

    #[test]
    fn json_that_isnt_a_component_is_empty() {
        let component = component_from_json(&serde_json::json!({"no": "content"}));
        assert!(format_component_spans(&component, [1.0; 4]).is_empty());
        assert_eq!(
            component_from_json(&serde_json::json!("hi")).plain_text(),
            "hi"
        );
    }

    #[test]
    fn native_spans_retain_resolved_interactions() {
        let component = Component::from_value(&serde_json::json!({
            "text": "parent ",
            "color": "gray",
            "click_event": {"action": "copy_to_clipboard", "value": "copied"},
            "extra": [{
                "text": "child",
                "color": "gold",
                "hover_event": {"action": "show_text", "value": {"text": "tooltip"}}
            }]
        }))
        .unwrap();
        let spans = format_component_spans(&component, [1.0; 4]);
        assert_eq!(spans.len(), 2);
        let parent = spans[0].component_style.as_ref().unwrap();
        assert_eq!(
            parent.click_event,
            Some(ClickEvent::CopyToClipboard("copied".into()))
        );
        let child = spans[1].component_style.as_ref().unwrap();
        assert_eq!(child.color, Some(0xffaa00));
        assert_eq!(child.click_event, parent.click_event);
        assert!(matches!(child.hover_event, Some(HoverEvent::Text(_))));
    }

    #[test]
    fn legacy_formatting_matches_vanilla_segment_reset_rules() {
        let white = WHITE;
        let spans = legacy_format_spans(&[TextSpan::new("a§cb§lc§rd".to_owned(), white)], true);
        assert_eq!(span_text(&spans), "abcd");
        assert_eq!(spans.len(), 4);
        assert_eq!(spans[0].color, white);
        assert_eq!(spans[1].color, rgb(0xff5555));
        assert!(!spans[1].bold);
        assert_eq!(spans[2].color, rgb(0xff5555));
        assert!(spans[2].bold);
        assert_eq!(spans[3].color, white);
        assert!(!spans[3].bold);
    }

    #[test]
    fn font_spans_consume_unknown_and_trailing_codes() {
        let plain = [TextSpan::new("plain".to_owned(), WHITE)];
        assert!(matches!(font_spans(&plain), Cow::Borrowed(_)));
        let coded = [TextSpan::new("a\u{00a7}zb\u{00a7}".to_owned(), WHITE)];
        assert_eq!(span_text(&font_spans(&coded)), "ab");
    }

    #[test]
    fn chat_colors_off_strips_only_legacy_codes() {
        let mut base = TextSpan::new("a§cb§lc§rd".to_owned(), rgb(0x55ffff));
        base.italic = true;
        let spans = legacy_format_spans(&[base], false);
        assert_eq!(span_text(&spans), "abcd");
        assert!(spans.iter().all(|span| span.color == rgb(0x55ffff)));
        assert!(spans.iter().all(|span| span.italic));
        assert!(spans.iter().all(|span| !span.bold));
    }
}
