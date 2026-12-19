//! Opening and closing chat, bed chat and Escape.

#[allow(unused_imports)]
use super::*;

impl ChatState {
    // TODO: vanilla times deletions on `Hud.tickCount` and ChatListener.tick
    // holds the delay queue (shifting `previousMessageTime`) while the game is
    // paused. Pomme has no paused tick clock, so both run on wall time here.
    pub fn tick(&mut self) {
        let now = Instant::now();
        let mut queue = std::mem::take(&mut self.delayed_deletions);
        queue.retain(|&(signature, deletable_after)| {
            now < deletable_after || self.delete_message_or_delay(signature, now).is_some()
        });
        self.delayed_deletions = queue;
        self.process_delayed_messages(now);
    }

    /// F3+D; vanilla `clearMessages(false)` keeps the sent-message history.
    /// Delayed messages are accepted first (`ChatListener.flushQueue`):
    /// dropping them unacknowledged made the next acknowledgement's window
    /// and checksum disagree with the server's, which kicks.
    pub fn clear_messages(&mut self) {
        self.flush_delayed_messages(Instant::now());
        self.delayed_deletions.clear();
        self.messages.clear();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Vanilla `ChatScreen.insertText(text, true)`, which a dialog's
    /// `suggest_command` runs on the chat it returns to: replaces the input.
    pub fn suggest(&mut self, text: String) {
        if self.open {
            self.pending_suggestion = Some(text);
        }
    }

    pub fn is_in_bed(&self) -> bool {
        self.open && self.in_bed
    }

    /// Vanilla `ChatComponent.openScreen`: restores the saved draft when the
    /// method allows it, else starts from the method's prefix.
    pub fn open(&mut self, method: ChatMethod, tree: Option<&CommandTree>) {
        let draft = self.latest_draft.clone().filter(|draft| match method {
            ChatMethod::Message => true,
            // A draft's method is fixed by its `/` when it was saved.
            ChatMethod::Command => draft.starts_with('/'),
        });
        match draft {
            Some(draft) => self.open_with(&draft, true, tree),
            None => {
                let prefix = match method {
                    ChatMethod::Message => "",
                    ChatMethod::Command => "/",
                };
                self.open_with(prefix, false, tree);
            }
        }
    }

    /// Vanilla `ChatScreen.init`. The initial `setValue` runs before the
    /// responder is attached, so it doesn't count as an edit.
    pub(super) fn open_with(&mut self, initial: &str, is_draft: bool, tree: Option<&CommandTree>) {
        self.open = true;
        self.in_bed = false;
        self.is_restored_draft = is_draft;
        self.history_pos = self.sent_history.len();
        self.history_buffer.clear();
        self.input.set_value(initial, f32::MAX, &|_| 0.0);
        self.input.set_focused(true);
        self.clear_suggestions();
        self.allow_suggestions = false;
        self.update_command_info(tree);
    }

    /// Opens `InBedChatScreen` the way `ChatComponent.openScreen` does, so a
    /// saved draft comes back.
    pub fn open_in_bed(&mut self, tree: Option<&CommandTree>) {
        self.open(ChatMethod::Message, tree);
        self.in_bed = true;
    }

    /// Vanilla `InBedChatScreen.onPlayerWokeUp`. Returns true when the screen
    /// closes and the mouse should be recaptured.
    pub fn on_player_woke_up(&mut self, tree: Option<&CommandTree>) -> bool {
        if !self.is_in_bed() {
            return false;
        }

        if self.is_restored_draft || self.input.value().is_empty() {
            self.close(ChatExitReason::Interrupted);
            true
        } else {
            // Vanilla replaces the bed screen with `ChatScreen(text, false)`.
            let text = self.input.value().to_owned();
            self.close(ChatExitReason::Done);
            self.open_with(&text, false, tree);
            false
        }
    }

    /// Vanilla `ChatScreen.removed`: what happens to the draft depends on why
    /// the screen went away.
    pub fn close(&mut self, reason: ChatExitReason) {
        // Eternal: closing ends a search, putting the draft back first.
        if let Some(draft) = self.search_draft.take() {
            self.input
                .set_value(&draft, f32::MAX, &|s: &str| s.len() as f32);
        }
        if self.open {
            let value = self.input.value();
            let discard = match reason {
                ChatExitReason::Interrupted => false,
                ChatExitReason::Intentional => !self.options.save_drafts,
                ChatExitReason::Done => true,
            };
            if discard || java_is_blank(value) {
                self.latest_draft = None;
            } else if !self.is_restored_draft {
                self.latest_draft = Some(value.to_owned());
            }
        }
        self.settings_parent = None;
        self.finish_close();
    }

    /// Chat Settings replace chat with the current screen as their parent.
    pub fn close_for_settings(&mut self) {
        let parent = (
            self.input.value().to_owned(),
            self.is_restored_draft,
            self.in_bed,
        );
        self.close(ChatExitReason::Interrupted);
        self.settings_parent = Some(parent);
    }

    /// Re-open the chat that Chat Settings replaced, preserving whether that
    /// parent was the sleeping chat screen.
    pub fn return_from_settings(&mut self, tree: Option<&CommandTree>) -> bool {
        let Some((initial, is_draft, in_bed)) = self.settings_parent.take() else {
            return false;
        };
        self.open_with(&initial, is_draft, tree);
        self.in_bed = in_bed;
        true
    }

    pub(super) fn finish_close(&mut self) {
        self.open = false;
        self.in_bed = false;
        self.is_restored_draft = false;
        self.input.set_focused(false);
        self.clear_suggestions();
        self.close_modal();
        self.reset_chat_scroll();
    }

    /// Vanilla key priority while ChatScreen is open: a child/overlay consumes
    /// Escape before the screen itself closes.
    pub fn handle_escape(&mut self) -> ChatEscape {
        // ConfirmScreen answers Escape with `callback.accept(false)`.
        if self.modal.is_some() {
            self.close_modal();
            return ChatEscape::Handled;
        }
        if !self.open {
            return ChatEscape::Handled;
        }
        if !self.suggestions.is_empty() {
            self.hide_suggestions();
            return ChatEscape::Handled;
        }
        // Eternal: Esc ends a Ctrl+F search before it closes the chat.
        if self.search_draft.is_some() {
            self.end_search = true;
            return ChatEscape::Handled;
        }
        if self.in_bed {
            return ChatEscape::WakeUp;
        }
        self.close(ChatExitReason::Intentional);
        ChatEscape::Closed
    }
}
