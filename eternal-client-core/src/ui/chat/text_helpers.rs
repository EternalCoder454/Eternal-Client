//! Input helpers: suggestions, Java whitespace rules, message normalizing and
//! command spans.

#[allow(unused_imports)]
use super::*;

/// Vanilla `EditBox.getScreenX` of byte `start` of `input`, in gui units,
/// clamped so a `width`-wide box stays on screen.
pub(super) fn input_screen_x(
    input: &str,
    start: usize,
    width: f32,
    screen_w: f32,
    gui_w: &dyn Fn(&str) -> f32,
) -> f32 {
    let screen_x = INPUT_X + input.get(..start).map_or(0.0, gui_w);
    screen_x.max(0.0).min(screen_w - width)
}

/// Byte offset for a UTF-16 code-unit offset (Java's `StringRange` counts
/// UTF-16 units). `None` if it lands mid-char or past the end.
pub(super) fn utf16_offset_to_byte(s: &str, utf16: usize) -> Option<usize> {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        if units == utf16 {
            return Some(i);
        }
        units += c.len_utf16();
    }
    (units == utf16).then_some(s.len())
}

/// Brigadier `Suggestion.apply`: `text` in place of `range` of `input`.
pub(super) fn apply_suggestion(input: &str, range: &Range<usize>, text: &str) -> Option<String> {
    Some(format!(
        "{}{text}{}",
        input.get(..range.start)?,
        input.get(range.end..)?
    ))
}

/// Vanilla `CommandSuggestions.getLastWordIndex`: just past the last `\s+`
/// run.
pub(super) fn last_word_index(text: &str) -> usize {
    text.rfind([' ', '\t', '\n', '\u{b}', '\u{c}', '\r'])
        .map_or(0, |i| i + 1)
}

/// ChatScreen's red commands/messages-not-allowed usage line.
pub(super) fn restricted_line(key: &str) -> Vec<TextSpan> {
    format_component_spans(
        &colored(Component::translate(key, Vec::new()), 0xff5555),
        common::WHITE,
    )
}

/// Vanilla `CommandSuggestions.getExceptionMessage` for a parse of the
/// command in `input` (which keeps its `/`).
pub(super) fn syntax_error_component(input: &str, error: &SyntaxError) -> Component {
    let message = Component::translate(
        error.key,
        error.args.iter().cloned().map(Argument::String).collect(),
    );
    match error.cursor {
        Some(cursor) => parse_error_component(input, cursor + 1, message),
        None => message,
    }
}

/// `command.context.parse_error` around `message` for an exception at byte
/// `cursor` of `input`, with Brigadier's `CommandSyntaxException.getContext`.
pub(super) fn parse_error_component(input: &str, cursor: usize, message: Component) -> Component {
    const CONTEXT_AMOUNT: usize = 10;
    let before = input.get(..cursor).unwrap_or(input);
    let position = utf16_len(before);
    let mut units = 0;
    let mut tail = before.len();
    for (i, c) in before.char_indices().rev() {
        units += c.len_utf16();
        if units > CONTEXT_AMOUNT {
            break;
        }
        tail = i;
    }
    let ellipsis = if position > CONTEXT_AMOUNT { "..." } else { "" };
    Component::translate(
        "command.context.parse_error",
        vec![
            Argument::Component(Box::new(message)),
            Argument::Number(position.to_string()),
            Argument::String(format!("{ellipsis}{}<--[HERE]", &before[tail..])),
        ],
    )
}

/// Java `Character.isWhitespace`: Unicode separators except the no-break
/// spaces, plus the ASCII controls Java counts.
pub(super) fn java_is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t'..='\r'
            | '\u{1c}'..='\u{1f}'
            | ' '
            | '\u{1680}'
            | '\u{2000}'..='\u{2006}'
            | '\u{2008}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

/// Java `String.isBlank` / commons-lang3 `StringUtils.isBlank`.
pub(super) fn java_is_blank(s: &str) -> bool {
    s.chars().all(java_is_whitespace)
}

/// Java `String.trim`: strips everything up to U+0020 from both ends.
pub(super) fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

pub(super) fn sort_suggestions_with_partial_first(
    options: Vec<ChatSuggestion>,
    partial: &str,
) -> Vec<ChatSuggestion> {
    let namespaced = format!("minecraft:{partial}");
    let (mut hits, misses): (Vec<ChatSuggestion>, Vec<ChatSuggestion>) = options
        .into_iter()
        .partition(|s| s.text.starts_with(partial) || s.text.starts_with(&namespaced));
    hits.extend(misses);
    hits
}

/// Vanilla `ChatScreen.normalizeChatMessage`:
/// `trimChatMessage(StringUtils.normalizeSpace(message.trim()))`.
pub(super) fn normalize_chat_message(s: &str) -> String {
    // commons-lang3 `normalizeSpace`: each `Character.isWhitespace` run
    // becomes one space and U+00A0 a plain one, then a Java trim.
    let mut spaced = String::with_capacity(s.len());
    let mut pending_space = false;
    for c in java_trim(s).chars() {
        if java_is_whitespace(c) {
            pending_space = !spaced.is_empty();
        } else {
            if pending_space {
                spaced.push(' ');
                pending_space = false;
            }
            spaced.push(if c == '\u{a0}' { ' ' } else { c });
        }
    }
    let collapsed = java_trim(&spaced);
    let mut out = truncate_to_utf16(collapsed, MAX_MESSAGE_LEN);
    // Java's `substring` keeps a split pair's high surrogate, which encodes
    // as `?`.
    if utf16_len(&out) == MAX_MESSAGE_LEN - 1
        && collapsed[out.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.len_utf16() == 2)
    {
        out.push('?');
    }
    out
}

/// Time-based fade for a closed-chat line. Matches vanilla
/// `ChatComponent.AlphaCalculator.timeBased`: full opacity until ~90% of the
/// lifetime, then a squared fade over the final ~10%.
pub(super) fn line_alpha(age_secs: f32) -> f32 {
    // TODO: vanilla ages lines on `Hud.tickCount`, which freezes while
    // paused; wall time keeps fading here as Pomme has no paused tick clock.
    let mut t = 1.0 - age_secs / MESSAGE_LIFETIME_SECS;
    t *= 10.0;
    t = t.clamp(0.0, 1.0);
    t * t
}

pub(super) fn command_input_spans(input: &str, tokens: &[CommandTokenRange]) -> Vec<TextSpan> {
    const ARGUMENT_COLORS: [[f32; 4]; 5] = [
        [0x55 as f32 / 255.0, 1.0, 1.0, 1.0],
        [1.0, 1.0, 0x55 as f32 / 255.0, 1.0],
        [0x55 as f32 / 255.0, 1.0, 0x55 as f32 / 255.0, 1.0],
        [1.0, 0x55 as f32 / 255.0, 1.0, 1.0],
        [1.0, 0xaa as f32 / 255.0, 0.0, 1.0],
    ];
    let literal = common::rgb(0xaaaaaa);
    let unparsed = common::rgb(0xff5555);
    let mut out = Vec::new();
    let mut cursor = 0usize;
    for token in tokens {
        let start = token.range.start.saturating_add(1).min(input.len());
        let end = token.range.end.saturating_add(1).min(input.len());
        if cursor < start {
            out.push(TextSpan::new(input[cursor..start].to_owned(), literal));
        }
        if start < end {
            let color = match token.kind {
                CommandTokenKind::Argument(index) => ARGUMENT_COLORS[index % ARGUMENT_COLORS.len()],
                CommandTokenKind::Unparsed => unparsed,
            };
            out.push(TextSpan::new(input[start..end].to_owned(), color));
        }
        cursor = end;
    }
    if cursor < input.len() {
        out.push(TextSpan::new(input[cursor..].to_owned(), literal));
    }
    if out.is_empty() {
        out.push(TextSpan::new(input.to_owned(), literal));
    }
    out
}

pub(super) fn slice_spans(spans: &[TextSpan], start: usize, end: usize) -> Vec<TextSpan> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    for span in spans {
        let span_start = offset;
        let span_end = offset + span.text.len();
        offset = span_end;
        if span_end <= start || span_start >= end {
            continue;
        }
        let local_start = start.saturating_sub(span_start).min(span.text.len());
        let local_end = end.saturating_sub(span_start).min(span.text.len());
        if local_start < local_end {
            out.push(span.with_text(span.text[local_start..local_end].to_owned()));
        }
    }
    out
}
