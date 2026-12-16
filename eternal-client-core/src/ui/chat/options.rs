//! Options, mentions, modal prompts and link opening.

#[allow(unused_imports)]
use super::*;

impl ChatState {
    /// Eternal: Ctrl+F. Searching swaps the draft out of the input for the
    /// query; stopping swaps it back.
    pub(super) fn toggle_search(&mut self, inner_w: f32, width_fn: &dyn Fn(&str) -> f32) {
        let restore = match self.search_draft.take() {
            Some(draft) => draft,
            None => {
                self.search_draft = Some(self.input.value().to_owned());
                String::new()
            }
        };
        self.input.set_value(&restore, inner_w, width_fn);
        self.clear_suggestions();
        self.scroll_pos = 0;
    }

    /// Eternal: whether a search, if one is running, shows `line`.
    pub(super) fn search_shows(&self, line: &ChatLine) -> bool {
        self.search_draft.is_none()
            || chat_extras::matches_search(&chat_extras::plain(&line.spans), self.input.value())
    }

    /// Eternal: finds the senders of lines that arrived since the last call,
    /// by name in `players` (name, UUID).
    pub fn resolve_heads<'a>(&mut self, players: impl Fn(&str) -> Option<String> + 'a) {
        for line in self.messages.iter_mut().rev() {
            if line.head != chat_extras::Head::Unresolved {
                break;
            }
            // A server that marks the sender itself (a head or a badge
            // next to the name) keeps only its own mark.
            if chat_extras::server_marks_sender(&line.spans) {
                line.head = chat_extras::Head::None;
                line.invalidate_wrap();
                continue;
            }
            let text = chat_extras::plain(&line.spans);
            line.head = match chat_extras::sender_name(&text).and_then(&players) {
                Some(uuid) => chat_extras::Head::Some(uuid),
                None => chat_extras::Head::None,
            };
            line.invalidate_wrap();
        }
    }

    /// Eternal: the local player's name, which a line mentions.
    pub fn set_mention_name(&mut self, name: &str) {
        self.mentions.set_name(name);
    }

    /// Eternal: the next pushed line is one the local player sent.
    pub fn mark_next_own(&mut self, own: bool) {
        self.next_own = own;
    }

    /// Eternal: whether a mention owes a ping, once.
    pub fn take_mention_ping(&mut self) -> bool {
        self.mentions.take_ping()
    }

    pub fn set_options(&mut self, options: ChatOptions) {
        let previous = self.options;
        let wrap_changed = (previous.width - options.width).abs() > f32::EPSILON
            || (previous.scale - options.scale).abs() > f32::EPSILON
            || previous.colors != options.colors
            // Eternal: timestamps and faces change what each line holds.
            || previous.timestamps != options.timestamps
            || previous.heads != options.heads;
        self.options = options;
        if wrap_changed {
            for message in &mut self.messages {
                message.invalidate_wrap();
            }
            self.scroll_pos = 0;
        }
        if previous.delay_secs > 0.0 && self.options.delay_secs <= 0.0 {
            self.flush_delayed_messages(Instant::now());
        }
    }

    pub fn has_pending_modal_prompt(&self) -> bool {
        self.modal.is_some()
    }

    /// Vanilla `ChatComponent.isChatFocused`: ChatScreen is the current
    /// screen, which a modal replaces.
    pub fn is_focused(&self) -> bool {
        self.open && self.modal.is_none()
    }

    pub fn only_secure(&self) -> bool {
        self.options.only_secure
    }

    pub fn request_command_confirmation(&mut self, command: String, kind: CommandConfirmationKind) {
        self.open_modal(ChatModal::Command(PendingCommand { command, kind }));
    }

    pub(super) fn open_modal(&mut self, modal: ChatModal) {
        self.modal = Some(modal);
        self.modal_buttons.clear();
        // Swapping the screen runs `ChatScreen.removed`.
        self.reset_chat_scroll();
    }

    pub(super) fn close_modal(&mut self) {
        self.modal = None;
        self.modal_buttons.clear();
    }

    /// Vanilla `ChatComponent.resetChatScroll`.
    pub fn reset_chat_scroll(&mut self) {
        self.scroll_pos = 0;
        self.new_message_since_scroll = false;
    }

    pub fn request_open_url(&mut self, url: String) -> Option<ChatUiAction> {
        let Ok(url) = crate::chat_component::parse_untrusted_url(url) else {
            return None;
        };
        if !self.options.links {
            return None;
        }
        if self.options.links_prompt {
            self.open_modal(ChatModal::Link { url });
            None
        } else {
            Some(ChatUiAction::OpenUrl(url))
        }
    }
}
