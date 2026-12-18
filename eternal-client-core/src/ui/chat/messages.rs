//! Adding, delaying, hiding and deleting messages.

#[allow(unused_imports)]
use super::*;

impl ChatState {
    pub fn push_message(&mut self, spans: Vec<TextSpan>) {
        self.push_message_with_source(spans, None, ChatMessageSource::SystemClient, None);
    }

    pub fn push_message_with_source(
        &mut self,
        spans: Vec<TextSpan>,
        signature: Option<[u8; 256]>,
        source: ChatMessageSource,
        tag: Option<ChatMessageTag>,
    ) {
        // Vanilla `handlePlayerChatMessage` reads Only Show Secure Chat when
        // the packet arrives, so toggling it later doesn't hide shown lines.
        let suppress_display = self.options.only_secure
            && source == ChatMessageSource::Player
            && matches!(tag, Some(ChatMessageTag::NotSecure));
        self.enqueue_or_accept(PendingChatLine {
            mention: false,
            spans,
            signature,
            ack_signature: signature,
            force_hidden_ack: false,
            suppress_display,
            source,
            tag,
        });
    }

    /// A message a plugin hid: never shown, but acknowledged as a shown one
    /// is, so the signed-chat chain stays in step with the server.
    pub fn push_message_hidden(
        &mut self,
        signature: Option<[u8; 256]>,
        source: ChatMessageSource,
        tag: Option<ChatMessageTag>,
    ) {
        self.enqueue_or_accept(PendingChatLine {
            mention: false,
            spans: Vec::new(),
            signature,
            ack_signature: signature,
            force_hidden_ack: false,
            suppress_display: true,
            source,
            tag,
        });
    }

    pub fn push_validation_error(
        &mut self,
        spans: Vec<TextSpan>,
        invalid_signature: Option<[u8; 256]>,
    ) {
        self.enqueue_or_accept(PendingChatLine {
            mention: false,
            spans,
            signature: None,
            ack_signature: invalid_signature,
            force_hidden_ack: true,
            suppress_display: false,
            source: ChatMessageSource::Player,
            tag: Some(ChatMessageTag::Error),
        });
    }

    pub fn push_fully_filtered(&mut self, signature: Option<[u8; 256]>) {
        self.enqueue_or_accept(PendingChatLine {
            mention: false,
            spans: Vec::new(),
            signature: None,
            ack_signature: signature,
            force_hidden_ack: true,
            suppress_display: true,
            source: ChatMessageSource::Player,
            tag: None,
        });
    }

    /// Vanilla `ChatListener.handleMessage`: player chat waits in the delay
    /// queue while the chat delay is running; system messages never do.
    pub(super) fn enqueue_or_accept(&mut self, pending: PendingChatLine) {
        let mut pending = pending;
        // Eternal: whether the line names us, judged as it arrives.
        let own = std::mem::take(&mut self.next_own);
        pending.mention = pending.source != ChatMessageSource::SystemClient
            && !pending.suppress_display
            && self
                .mentions
                .matches(&chat_extras::plain(&pending.spans), own);
        let now = Instant::now();
        if pending.source == ChatMessageSource::Player && self.will_delay_messages(now) {
            self.delayed_messages.push_back(pending);
        } else {
            self.accept_pending_message(pending, now);
        }
    }

    pub(super) fn source_visible(&self, source: ChatMessageSource) -> bool {
        match source {
            ChatMessageSource::SystemClient => true,
            ChatMessageSource::SystemServer => {
                self.options.visibility != ChatVisibilitySetting::Hidden
            }
            ChatMessageSource::Player => self.options.visibility == ChatVisibilitySetting::Full,
        }
    }

    pub(super) fn will_delay_messages(&self, now: Instant) -> bool {
        if self.options.delay_secs <= 0.0 {
            return false;
        }
        self.previous_message_time.is_some_and(|previous| {
            now.duration_since(previous).as_secs_f32() < self.options.delay_secs
        })
    }

    pub(super) fn accept_pending_message(
        &mut self,
        pending: PendingChatLine,
        now: Instant,
    ) -> bool {
        if pending.suppress_display || !self.source_visible(pending.source) {
            self.mark_processed(pending.ack_signature, false);
            return false;
        }
        let PendingChatLine {
            spans,
            signature,
            ack_signature,
            force_hidden_ack,
            source,
            tag,
            mention,
            ..
        } = pending;
        // Eternal: an unsigned line repeating the last one stacks onto it.
        if self.options.stack_repeats
            && signature.is_none()
            && let Some(last) = self.messages.back_mut()
            && last.signature.is_none()
            && last.source == source
            && last.tag == tag
            && chat_extras::plain(&last.spans) == chat_extras::plain(&spans)
        {
            last.repeats += 1;
            last.received = now;
            last.time = chat_extras::clock();
            last.invalidate_wrap();
            self.mark_processed(ack_signature, !force_hidden_ack);
            return true;
        }
        self.messages.push_back(ChatLine {
            spans,
            received: now,
            signature,
            source,
            tag,
            wrapped: OnceCell::new(),
            time: chat_extras::clock(),
            repeats: 0,
            head: chat_extras::Head::Unresolved,
            mention,
        });
        if self.messages.len() > MAX_MESSAGES {
            self.messages.pop_front();
        }
        if mention {
            self.mentions.note(now, self.options.mention_sound);
        }
        // A new line while scrolled keeps the view anchored (vanilla
        // ChatComponent.addMessage shifts the scrollbar by one).
        if self.scroll_pos > 0 {
            self.new_message_since_scroll = true;
            self.scroll_pos += 1;
        }
        self.mark_processed(ack_signature, !force_hidden_ack);
        if source == ChatMessageSource::Player {
            self.previous_message_time = Some(now);
        }
        true
    }

    /// Vanilla `markMessageAsProcessed`.
    pub(super) fn mark_processed(&mut self, signature: Option<[u8; 256]>, shown: bool) {
        if let Some(signature) = signature {
            self.chat_marks
                .push(ChatMark::Processed { signature, shown });
        }
    }

    /// Vanilla `LastSeenMessagesTracker.ignorePending` on a deletion.
    pub fn ignore_pending(&mut self, signature: [u8; 256]) {
        self.chat_marks.push(ChatMark::Deleted { signature });
    }

    pub fn take_chat_marks(&mut self) -> Vec<ChatMark> {
        std::mem::take(&mut self.chat_marks)
    }

    /// A new play session's chat (configuration start, or a login): vanilla
    /// `handleConfigurationStart` flushes the delay queue before its last
    /// acknowledgement. Their marks, and any not yet sent, belonged to the
    /// last session's tracker; the net thread resets it on login, so they're
    /// dropped here instead of landing on the new one, which raised its
    /// offset with nothing pending on the server and got the player kicked
    /// on a proxy switch.
    pub fn new_chat_session(&mut self) {
        self.flush_delayed_messages(Instant::now());
        self.chat_marks.clear();
    }

    pub(super) fn flush_delayed_messages(&mut self, now: Instant) {
        while let Some(message) = self.delayed_messages.pop_front() {
            self.accept_pending_message(message, now);
        }
        self.previous_message_time = None;
    }

    pub(super) fn process_delayed_messages(&mut self, now: Instant) {
        if self.delayed_messages.is_empty() {
            return;
        }
        if self.options.delay_secs <= 0.0 {
            self.flush_delayed_messages(now);
            return;
        }
        if self.will_delay_messages(now) {
            return;
        }
        while let Some(message) = self.delayed_messages.pop_front() {
            if self.accept_pending_message(message, now) {
                break;
            }
        }
    }

    pub(super) fn accept_next_delayed_message(&mut self) {
        if let Some(message) = self.delayed_messages.pop_front() {
            self.accept_pending_message(message, Instant::now());
        }
    }

    pub fn delete_message(&mut self, signature: [u8; 256]) {
        if let Some(index) = self
            .delayed_messages
            .iter()
            .position(|message| message.signature.as_ref() == Some(&signature))
        {
            self.delayed_messages.remove(index);
            return;
        }
        if let Some(deletable_after) = self.delete_message_or_delay(signature, Instant::now()) {
            self.delayed_deletions.push((signature, deletable_after));
        }
    }

    /// Vanilla `deleteMessageOrDelay`: when the message is too new to delete,
    /// the time it becomes deletable (60 ticks after it was added).
    pub(super) fn delete_message_or_delay(
        &mut self,
        signature: [u8; 256],
        now: Instant,
    ) -> Option<Instant> {
        let line = self
            .messages
            .iter_mut()
            .find(|line| line.signature.as_ref() == Some(&signature))?;
        let deletable_after = line.received + std::time::Duration::from_secs(3);
        if now < deletable_after {
            return Some(deletable_after);
        }
        let mut marker = TextSpan::new(
            eternal_text::lang::translate("chat.deleted_marker")
                .unwrap_or("<message deleted>")
                .to_owned(),
            common::rgb(0xaaaaaa),
        );
        marker.italic = true;
        line.spans = vec![marker];
        line.signature = None;
        line.source = ChatMessageSource::SystemServer;
        line.tag = Some(ChatMessageTag::System);
        line.invalidate_wrap();
        None
    }
}
