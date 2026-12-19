//! ChatState: creation, restored history and search.

#[allow(unused_imports)]
use super::*;

impl ChatState {
    /// Each received line's plain text, oldest first.
    #[cfg(feature = "test-harness")]
    pub fn message_texts(&self) -> impl Iterator<Item = String> + '_ {
        self.messages
            .iter()
            .map(|line| line.spans.iter().map(|span| span.text.as_str()).collect())
    }

    pub fn new() -> Self {
        Self {
            options: ChatOptions::default(),
            messages: VecDeque::new(),
            input: TextFieldState::new(MAX_MESSAGE_LEN),
            custom_completions: Vec::new(),
            open: false,
            in_bed: false,
            sent_history: VecDeque::new(),
            history_pos: 0,
            history_buffer: String::new(),
            scroll_pos: 0,
            new_message_since_scroll: false,
            suggestions: Vec::new(),
            suggest_index: 0,
            suggest_offset: 0,
            suggest_original: String::new(),
            suggest_range: 0..0,
            tab_cycles: false,
            keep_suggestions: false,
            allow_suggestions: false,
            pending_suggestions: None,
            pending_suggestions_id: -1,
            current_parse: None,
            command_usage: Vec::new(),
            command_usage_start: None,
            outgoing_request: None,
            hit_regions: Vec::new(),
            suggestion_regions: Vec::new(),
            queue_region: None,
            pending_suggestion: None,
            last_suggestion_cursor: None,
            modal: None,
            modal_buttons: Vec::new(),
            delayed_deletions: Vec::new(),
            delayed_messages: VecDeque::new(),
            chat_marks: Vec::new(),
            previous_message_time: None,
            latest_draft: None,
            is_restored_draft: false,
            settings_parent: None,
            search_draft: None,
            end_search: false,
            mentions: chat_mention::Mentions::new(),
            next_own: false,
            copied: None,
        }
    }

    /// Eternal: a chat holding what the last connection's did.
    pub fn restored() -> Self {
        let mut chat = Self::new();
        let (lines, sent) = chat_extras::restore();
        chat.messages = lines
            .into_iter()
            .map(|line| ChatLine {
                spans: line.spans,
                received: line.received,
                signature: None,
                source: ChatMessageSource::SystemClient,
                tag: None,
                wrapped: OnceCell::new(),
                time: line.time,
                repeats: line.repeats,
                head: line.head,
                mention: false,
            })
            .collect();
        chat.history_pos = sent.len();
        chat.sent_history = sent;
        chat
    }

    /// Eternal: puts the previous connection's chat before this one's when
    /// it was only kept after this chat was built.
    pub fn adopt_late_history(&mut self) {
        let Some(lines) = chat_extras::take_late() else {
            return;
        };
        for line in lines.into_iter().rev() {
            self.messages.push_front(ChatLine {
                spans: line.spans,
                received: line.received,
                signature: None,
                source: ChatMessageSource::SystemClient,
                tag: None,
                wrapped: OnceCell::new(),
                time: line.time,
                repeats: line.repeats,
                head: line.head,
                mention: false,
            });
        }
    }
}
