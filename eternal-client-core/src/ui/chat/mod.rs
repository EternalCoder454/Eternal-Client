use std::cell::OnceCell;
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

// Eternal: in `eternal_game::chat` (2026-12-15 crate split).
pub use eternal_game::chat::{ChatMessageSource, ChatMessageTag, ChatSuggestion};
// Eternal: in `eternal_game::client_options` (2026-12-15 crate split).
pub use eternal_game::client_options::{ChatOptions, ChatVisibilitySetting};
use eternal_game::net::sender::ChatMark;
use eternal_input::chat_component::{
    Argument, ClickEvent, Component, HoverEvent, ResolvedStyle, list_elements, normalize_identifier,
};
use eternal_input::input::KeyBindings;
use eternal_net::commands::{
    CommandParse, CommandTokenKind, CommandTokenRange, CommandTree, SyntaxError,
    UnattendedCommandCheck, UsageLine,
};
use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, SpriteId, TooltipLine};
use eternal_text::text::{
    TextSpan, format_component_spans, format_component_spans_with_bindings,
    format_component_spans_with_parent_and_bindings, legacy_format_spans, parse_uuid_value,
    with_alpha,
};
use pomme_item::components::{AttributeModifiers, MaxDamage, Rarity};
use pomme_registry::builtin::ItemKind;
use simdnbt::owned::{NbtCompound, NbtTag};

use super::confirm_screen::{CONFIRM_BUTTON_WIDTH, ConfirmScreen};
use super::{chat_extras, chat_mention, common};
// Eternal: in `eternal_text::text` (2026-12-15 crate split).
pub use crate::ui::text::{clip_spans, wrap_spans};
use crate::ui::text_edit::{
    SystemClipboard, TextFieldState, TextInputEvent, truncate_to_utf16, utf16_len,
};

mod state_core;
#[allow(unused_imports)]
pub use state_core::*;
mod options;
#[allow(unused_imports)]
pub use options::*;
mod messages;
#[allow(unused_imports)]
pub use messages::*;
mod open_close;
#[allow(unused_imports)]
pub use open_close::*;
mod suggestions;
#[allow(unused_imports)]
pub use suggestions::*;
mod input;
#[allow(unused_imports)]
pub use input::*;
mod build;
#[allow(unused_imports)]
pub use build::*;
mod tooltips;
#[allow(unused_imports)]
pub use tooltips::*;
mod text_helpers;
#[allow(unused_imports)]
pub use text_helpers::*;

pub(crate) const MAX_MESSAGES: usize = 100;
const CHAT_X: f32 = 4.0;
const BOTTOM_MARGIN: f32 = 40.0;
const MESSAGE_LIFETIME_SECS: f32 = 10.0;
const TAG_TOOLTIP_MAX_WIDTH: f32 = 210.0;
const INPUT_HEIGHT: f32 = 12.0;
/// ChatScreen's EditBox x, in GUI units.
const INPUT_X: f32 = 4.0;
const MAX_MESSAGE_LEN: usize = 256;
/// `Options.getBackgroundColor(Integer.MIN_VALUE)` with the default Text
/// Background "Chat Only", which Pomme doesn't expose.
const INPUT_BG_ALPHA: f32 = 128.0 / 255.0;

const SUGGEST_ROW_H: f32 = 12.0;
const MAX_SUGGESTION_ROWS: usize = 10;
const SUGGEST_BG_ALPHA: f32 = 208.0 / 255.0;

/// Black at `alpha`, as vanilla's chat and suggestion backgrounds fill.
fn black(alpha: f32) -> [f32; 4] {
    [0.0, 0.0, 0.0, alpha]
}

fn push_fill(elements: &mut Vec<MenuElement>, [x, y, w, h]: [f32; 4], color: [f32; 4]) {
    elements.push(MenuElement::Rect {
        x,
        y,
        w,
        h,
        corner_radius: 0.0,
        color,
    });
}

/// `component` with its style's color set to `rgb`.
fn colored(mut component: Component, rgb: u32) -> Component {
    component.style.color = Some(rgb);
    component
}
const SUGGEST_TEXT: [f32; 4] = [0.667, 0.667, 0.667, 1.0];
const SUGGEST_SELECTED: [f32; 4] = [1.0, 1.0, 0.0, 1.0];
// Vanilla EditBox suggestion color, 0xFF808080.
const GHOST_TEXT: [f32; 4] = [0.5, 0.5, 0.5, 1.0];
// Vanilla EditBox caret color, 0xFFD0D0D0.
const CARET_COLOR: [f32; 4] = [0.816, 0.816, 0.816, 1.0];

pub struct StyleHitRegion {
    rect: [f32; 4],
    style: Arc<ResolvedStyle>,
}

/// Records a hit region for each styled span of a line drawn from `x`.
pub fn push_hit_regions(
    regions: &mut Vec<StyleHitRegion>,
    spans: &[TextSpan],
    mut x: f32,
    y: f32,
    h: f32,
    span_w: &dyn Fn(&TextSpan) -> f32,
) {
    for span in spans {
        let w = span_w(span);
        if let Some(style) = &span.component_style
            && w > 0.0
        {
            regions.push(StyleHitRegion {
                rect: [x, y, w, h],
                style: style.clone(),
            });
        }
        x += w;
    }
}

pub fn style_at(regions: &[StyleHitRegion], cursor: (f32, f32)) -> Option<Arc<ResolvedStyle>> {
    regions
        .iter()
        .find(|region| common::hit_test(cursor, region.rect))
        .map(|region| region.style.clone())
}

/// Vanilla `ChatComponent.ChatMethod`: which key opened chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatMethod {
    Message,
    Command,
}

/// What Escape did on the chat screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatEscape {
    /// A modal or the suggestion list took it, or chat wasn't open.
    Handled,
    Closed,
    /// `InBedChatScreen.onClose`: ask to leave the bed; the screen stays up.
    WakeUp,
}

/// Vanilla `ChatScreen.ExitReason`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatExitReason {
    /// Another screen replaced chat (death, chat settings).
    Interrupted,
    /// Escape or the close key.
    Intentional,
    /// Submitted.
    Done,
}

/// Completions and the input range they replace, as vanilla `Suggestions`.
#[derive(Clone, Debug)]
struct SuggestionSet {
    range: Range<usize>,
    list: Vec<ChatSuggestion>,
}

/// Vanilla `CommandSuggestions.pendingSuggestions`.
#[derive(Debug)]
enum PendingSuggestions {
    Done(SuggestionSet),
    /// Waiting on `ClientboundCommandSuggestions` for `request`; `local` is
    /// what an empty answer leaves.
    Awaiting {
        request: String,
        local: SuggestionSet,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChatUiAction {
    OpenUrl(String),
    OpenChatSettings,
    RunCommand(String),
    RunCommandUnsigned(String),
    Custom {
        id: String,
        payload: Option<simdnbt::owned::NbtTag>,
    },
    ShowDialog(pomme_text::DialogHolder),
}

pub struct ChatBuildContext<'a> {
    pub screen_w: f32,
    pub screen_h: f32,
    pub gui_scale: f32,
    pub cursor: (f32, f32),
    pub clicked: bool,
    /// Eternal: a right-click copies the line under it.
    pub right_clicked: bool,
    pub shift: bool,
    /// A screen (a server dialog) covers the chat: it draws as the Hud's
    /// unfocused backlog and takes no input.
    pub covered: bool,
    pub command_tree: Option<&'a CommandTree>,
    pub advanced_item_tooltips: bool,
    pub key_bindings: &'a KeyBindings,
    pub text_width_fn: &'a dyn Fn(&str, f32) -> f32,
    pub spans_width_fn: &'a dyn Fn(&[TextSpan], f32) -> f32,
}

type DisplayLine = (Vec<TextSpan>, f32, Option<ChatMessageTag>, bool, usize);

struct ChatLine {
    spans: Vec<TextSpan>,
    received: Instant,
    signature: Option<[u8; 256]>,
    source: ChatMessageSource,
    tag: Option<ChatMessageTag>,
    /// Lazily wrapped display lines (vanilla `trimmedMessages`).
    wrapped: OnceCell<Vec<Vec<TextSpan>>>,
    /// Eternal: when it arrived (`HH:MM`), how many times more it came, and
    /// its sender's face (`chat_extras`).
    time: String,
    repeats: u32,
    head: chat_extras::Head,
    /// Eternal: it names the local player.
    mention: bool,
}

struct PendingChatLine {
    /// Eternal: it names the local player.
    mention: bool,
    spans: Vec<TextSpan>,
    /// The shown line's signature; vanilla's validation-error markers have
    /// none.
    signature: Option<[u8; 256]>,
    /// What the last-seen tracker acknowledges once the line is handled,
    /// so a validation-error marker can ack the invalid packet as hidden.
    ack_signature: Option<[u8; 256]>,
    force_hidden_ack: bool,
    suppress_display: bool,
    source: ChatMessageSource,
    tag: Option<ChatMessageTag>,
}

impl ChatLine {
    fn wrapped(
        &self,
        chat_width: f32,
        options: &ChatOptions,
        width0: &dyn Fn(&[TextSpan]) -> f32,
    ) -> &[Vec<TextSpan>] {
        self.wrapped.get_or_init(|| {
            let mut max_width = if matches!(self.tag, Some(ChatMessageTag::Modified { .. })) {
                // Vanilla reserves icon.width + margin-left + 2 = 9 + 4 + 2.
                chat_width - 15.0
            } else {
                chat_width
            };
            // Eternal: the time before the line, the repeats after it, and
            // room for the sender's face.
            if self.head_shown(options) {
                max_width -= chat_extras::HEAD_INDENT;
            }
            let mut spans: Vec<TextSpan> = chat_extras::prefix(&self.time, options.timestamps)
                .into_iter()
                .collect();
            spans.extend(legacy_format_spans(&self.spans, options.colors));
            spans.extend(chat_extras::suffix(self.repeats));
            wrap_spans(&spans, max_width.max(1.0), width0)
        })
    }

    fn invalidate_wrap(&mut self) {
        self.wrapped = OnceCell::new();
    }

    /// Eternal: whether the line is drawn with its sender's face.
    fn head_shown(&self, options: &ChatOptions) -> bool {
        options.heads && self.head.uuid().is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandConfirmationKind {
    SignatureRequired,
    PermissionsRequired,
    ParseErrors,
}

impl CommandConfirmationKind {
    /// The confirmation vanilla asks for after `check`; `None` sends the
    /// command as is.
    pub fn for_check(check: UnattendedCommandCheck) -> Option<Self> {
        match check {
            UnattendedCommandCheck::NoIssues => None,
            UnattendedCommandCheck::SignatureRequired => Some(Self::SignatureRequired),
            UnattendedCommandCheck::PermissionsRequired => Some(Self::PermissionsRequired),
            UnattendedCommandCheck::ParseErrors => Some(Self::ParseErrors),
        }
    }

    fn message_key(self) -> &'static str {
        match self {
            Self::SignatureRequired => "multiplayer.confirm_command.signature_required",
            Self::PermissionsRequired => "multiplayer.confirm_command.permissions_required",
            Self::ParseErrors => "multiplayer.confirm_command.parse_errors",
        }
    }

    fn accept_key(self) -> &'static str {
        match self {
            // `openSignedCommandSendConfirmationWindow` only offers
            // suggest_command without a screen to return to; chat is one.
            Self::SignatureRequired => "chat.copy",
            Self::PermissionsRequired | Self::ParseErrors => {
                "multiplayer.confirm_command.run_command"
            }
        }
    }
}

#[derive(Clone, Debug)]
struct PendingCommand {
    command: String,
    kind: CommandConfirmationKind,
}

/// The ConfirmScreen vanilla swaps in for ChatScreen; answering it returns to
/// the same live chat input.
#[derive(Clone, Debug)]
enum ChatModal {
    /// `Screen.clickUrlAction`'s untrusted ConfirmLinkScreen.
    Link { url: String },
    /// `ClientPacketListener.openSendConfirmationWindow`.
    Command(PendingCommand),
}

impl ChatModal {
    fn confirm_screen(&self) -> ConfirmScreen {
        match self {
            Self::Link { url } => ConfirmScreen {
                title: Component::translate("chat.link.confirm", Vec::new()),
                message: Component::text(url.clone()),
                warning: Some(colored(
                    Component::translate("chat.link.warning", Vec::new()),
                    0xffcccc,
                )),
                buttons: vec![
                    ("gui.yes", CONFIRM_LINK_BUTTON_WIDTH),
                    ("chat.copy", CONFIRM_LINK_BUTTON_WIDTH),
                    ("gui.no", CONFIRM_LINK_BUTTON_WIDTH),
                ],
            },
            Self::Command(pending) => ConfirmScreen {
                title: Component::translate("multiplayer.confirm_command.title", Vec::new()),
                message: Component::translate(
                    pending.kind.message_key(),
                    vec![Argument::Component(Box::new(colored(
                        Component::text(pending.command.clone()),
                        0xffff55,
                    )))],
                ),
                warning: None,
                buttons: vec![
                    (pending.kind.accept_key(), CONFIRM_BUTTON_WIDTH),
                    ("gui.back", CONFIRM_BUTTON_WIDTH),
                ],
            },
        }
    }
}

pub struct ChatState {
    options: ChatOptions,
    messages: VecDeque<ChatLine>,
    input: TextFieldState,
    /// Eternal: `ClientboundCustomChatCompletionsPacket`'s entries.
    custom_completions: Vec<String>,
    open: bool,
    /// Vanilla `InBedChatScreen`: Enter submits without closing.
    in_bed: bool,
    /// Sent messages for Up/Down recall (vanilla `recentChat`): consecutive
    /// duplicates collapse, capped at 100.
    sent_history: VecDeque<String>,
    /// Index into `sent_history`; `len()` means "the draft" (vanilla
    /// `historyPos`).
    history_pos: usize,
    /// The in-progress draft, saved while browsing history (vanilla
    /// `historyBuffer`).
    history_buffer: String,
    /// Wrapped lines scrolled up from the bottom (vanilla `chatScrollbarPos`);
    /// clamped against the wrapped total in `build`.
    scroll_pos: usize,
    /// Vanilla `newMessageSinceScroll`: changes the open-chat scrollbar color
    /// when new text arrives while the user is reading older lines.
    new_message_since_scroll: bool,
    /// The showing `SuggestionsList` (empty when hidden): its entries,
    /// `current` and `offset`.
    suggestions: Vec<ChatSuggestion>,
    suggest_index: usize,
    suggest_offset: usize,
    /// The list's `originalContents` and the range its entries replace.
    suggest_original: String,
    suggest_range: Range<usize>,
    tab_cycles: bool,
    /// Vanilla `CommandSuggestions.keepSuggestions`, set while applying one.
    keep_suggestions: bool,
    /// Whether finished completions may show the list by themselves; off
    /// on open and after a history recall, until the next edit.
    allow_suggestions: bool,
    pending_suggestions: Option<PendingSuggestions>,
    /// Vanilla `ClientSuggestionProvider.pendingSuggestionsId`.
    pending_suggestions_id: i32,
    /// Vanilla `CommandSuggestions.currentParse`, kept until the input
    /// changes.
    current_parse: Option<CommandParse>,
    /// Vanilla `commandUsage`: built on edits and when completions finish,
    /// not per frame.
    command_usage: Vec<Vec<TextSpan>>,
    /// The input byte the usage box is drawn from; `None` pins it to x = 0.
    command_usage_start: Option<usize>,
    /// Drained once per frame by the game loop and sent as
    /// `ServerboundCommandSuggestion`.
    outgoing_request: Option<(u32, String)>,
    /// Physical rectangles of styled chat spans as last drawn, for hover and
    /// click lookup (vanilla's active-text collector).
    hit_regions: Vec<StyleHitRegion>,
    /// Physical rectangles of the visible command-suggestion rows.
    suggestion_regions: Vec<(usize, [f32; 4])>,
    queue_region: Option<[f32; 4]>,
    /// A dialog's `suggest_command` for the chat under it
    /// (`ChatScreen.insertText`), set into the input at the next build.
    pending_suggestion: Option<String>,
    last_suggestion_cursor: Option<(f32, f32)>,
    modal: Option<ChatModal>,
    /// The modal's button rectangles as last drawn; a click only counts once
    /// they exist.
    modal_buttons: Vec<[f32; 4]>,
    delayed_deletions: Vec<([u8; 256], Instant)>,
    delayed_messages: VecDeque<PendingChatLine>,
    /// Last-seen updates in the order they happened, for the network loop.
    chat_marks: Vec<ChatMark>,
    previous_message_time: Option<Instant>,
    latest_draft: Option<String>,
    is_restored_draft: bool,
    /// Input, draft flag, and bed-screen mode of a chat screen that Chat
    /// Settings replaced, re-opened when settings close (vanilla re-inits
    /// the parent screen).
    settings_parent: Option<(String, bool, bool)>,
    /// Eternal: while Ctrl+F searches the backlog, the draft the search
    /// replaced in the input.
    search_draft: Option<String>,
    /// Eternal: Esc ended a search; the draft comes back on the next
    /// input pass, which knows the field's width.
    end_search: bool,
    /// Eternal: who counts as a mention, and the ping owed.
    mentions: chat_mention::Mentions,
    /// Eternal: the next pushed line is one the local player sent.
    next_own: bool,
    /// Eternal: when and where a right-click last copied a line.
    copied: Option<(Instant, (f32, f32))>,
}

/// Eternal: the backlog and what was sent outlive the connection.
#[cfg(not(test))]
impl Drop for ChatState {
    fn drop(&mut self) {
        let lines = self
            .messages
            .drain(..)
            .map(|line| chat_extras::KeptLine {
                spans: line.spans,
                received: line.received,
                time: line.time,
                repeats: line.repeats,
                head: line.head,
            })
            .collect();
        chat_extras::keep(lines, std::mem::take(&mut self.sent_history));
    }
}

#[cfg(test)]
mod tests;
