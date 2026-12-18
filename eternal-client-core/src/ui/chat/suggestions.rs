//! Scrolling, history, command suggestions and usage.

#[allow(unused_imports)]
use super::*;

impl ChatState {
    pub(super) fn lines_per_page(&self) -> usize {
        let height = self.options.height_px(self.is_focused());
        (height / self.options.line_height()).floor().max(1.0) as usize
    }

    /// Scroll the message backlog by wrapped lines; positive is up (vanilla
    /// `scrollChat`). The upper clamp happens in `build`, where wrap counts
    /// are known.
    pub fn scroll_chat(&mut self, delta: i32) {
        if self.open {
            self.scroll_pos = self.scroll_pos.saturating_add_signed(delta as isize);
            if self.scroll_pos == 0 {
                self.new_message_since_scroll = false;
            }
        }
    }

    /// The list's visible row count and furthest scroll offset.
    pub(super) fn suggestion_window(&self) -> (usize, usize) {
        let visible = self.suggestions.len().min(MAX_SUGGESTION_ROWS);
        (visible, self.suggestions.len() - visible)
    }

    /// The index of the suggestion row under `cursor`, as last drawn.
    pub(super) fn suggestion_at(&self, cursor: (f32, f32)) -> Option<usize> {
        self.suggestion_regions
            .iter()
            .find(|(_, rect)| common::hit_test(cursor, *rect))
            .map(|&(index, _)| index)
    }

    pub(super) fn keep_suggestion_visible(&mut self) {
        if self.suggestions.is_empty() {
            self.suggest_offset = 0;
            return;
        }
        let (visible, max_offset) = self.suggestion_window();
        if self.suggest_index < self.suggest_offset {
            self.suggest_offset = self.suggest_index.min(max_offset);
        } else if self.suggest_index >= self.suggest_offset + visible {
            self.suggest_offset = (self.suggest_index + 1 - visible).min(max_offset);
        }
    }

    /// Vanilla `SuggestionsList.mouseScrolled` gets first refusal when the
    /// pointer is over the completion rectangle; otherwise ChatScreen scrolls
    /// the message backlog by one line with Shift or seven lines normally.
    pub fn handle_scroll(&mut self, cursor: (f32, f32), delta: f32, shift: bool) {
        if !self.is_focused() || delta == 0.0 {
            return;
        }
        let step = delta.clamp(-1.0, 1.0);
        if !self.suggestions.is_empty() && self.suggestion_at(cursor).is_some() {
            let (_, max_offset) = self.suggestion_window();
            let next = (self.suggest_offset as f32 - step).trunc() as isize;
            self.suggest_offset = next.clamp(0, max_offset as isize) as usize;
            return;
        }
        let multiplier = if shift { 1.0 } else { 7.0 };
        self.scroll_chat((step * multiplier) as i32);
    }

    /// Up/Down sent-message recall, vanilla `ChatScreen.moveInHistory`.
    pub(super) fn move_in_history(
        &mut self,
        delta: i32,
        inner_w: f32,
        width_fn: &dyn Fn(&str) -> f32,
        tree: Option<&CommandTree>,
    ) {
        let end = self.sent_history.len();
        let target = self
            .history_pos
            .saturating_add_signed(delta as isize)
            .min(end);
        if target == self.history_pos {
            return;
        }
        if target == end {
            self.history_pos = end;
            let draft = self.history_buffer.clone();
            self.set_input_value(&draft, inner_w, width_fn, tree);
            return;
        }
        if self.history_pos == end {
            self.history_buffer = self.input.value().to_string();
        }
        let entry = self.sent_history[target].clone();
        self.set_input_value(&entry, inner_w, width_fn, tree);
        self.set_allow_suggestions(false);
        self.history_pos = target;
    }

    /// Vanilla `EditBox.setValue` (or `insertText`) followed by its responder,
    /// `ChatScreen.onEdited`: every programmatic value change goes through
    /// here.
    pub(super) fn set_input_value(
        &mut self,
        value: &str,
        inner_w: f32,
        width_fn: &dyn Fn(&str) -> f32,
        tree: Option<&CommandTree>,
    ) {
        self.input.set_value(value, inner_w, width_fn);
        self.on_edited(tree);
    }

    pub(super) fn on_edited(&mut self, tree: Option<&CommandTree>) {
        self.set_allow_suggestions(true);
        self.update_command_info(tree);
        self.is_restored_draft = false;
    }

    pub(super) fn set_allow_suggestions(&mut self, allow: bool) {
        self.allow_suggestions = allow;
        if !allow {
            self.hide_suggestions();
        }
    }

    /// Vanilla `ChatComponent.addRecentChat`: consecutive duplicates collapse.
    pub(super) fn add_recent_chat(&mut self, msg: &str) {
        if self.sent_history.back().map(String::as_str) != Some(msg) {
            self.sent_history.push_back(msg.to_string());
            if self.sent_history.len() > MAX_MESSAGES {
                self.sent_history.pop_front();
            }
        }
    }

    /// Eternal: the server's custom completions, for a plain message.
    pub fn set_custom_completions(&mut self, entries: Vec<String>) {
        self.custom_completions = entries;
    }

    /// Vanilla `CommandSuggestions.hide`.
    pub(super) fn hide_suggestions(&mut self) {
        self.suggestions.clear();
        self.suggest_index = 0;
        self.suggest_offset = 0;
        self.tab_cycles = false;
    }

    /// A fresh `CommandSuggestions`, as each `ChatScreen.init` builds.
    pub(super) fn clear_suggestions(&mut self) {
        self.hide_suggestions();
        self.pending_suggestions = None;
        self.current_parse = None;
        self.command_usage.clear();
        self.command_usage_start = None;
    }

    /// Vanilla `CommandSuggestions.updateCommandInfo`: completes the input up
    /// to the caret on every edit, asking the server where an argument could
    /// follow. Whether the result shows by itself is `update_usage_info`'s
    /// call.
    pub(super) fn update_command_info(&mut self, tree: Option<&CommandTree>) {
        let value = self.input.value().to_owned();
        let command = value.strip_prefix('/');
        if self
            .current_parse
            .as_ref()
            .is_some_and(|parse| Some(parse.input()) != command)
        {
            self.current_parse = None;
        }
        if !self.keep_suggestions {
            self.hide_suggestions();
        }
        self.command_usage.clear();
        self.command_usage_start = None;
        let cursor = self.input.cursor();
        if let Some(command) = command {
            let Some(tree) = tree else {
                self.pending_suggestions = None;
                return;
            };
            let parse = self
                .current_parse
                .get_or_insert_with(|| tree.parse_command(command));
            if cursor < 1 || (!self.suggestions.is_empty() && self.keep_suggestions) {
                return;
            }
            let local = tree.completions(parse, cursor - 1);
            let needs_server = local.needs_server;
            let local = SuggestionSet {
                range: local.start + 1..cursor,
                list: local
                    .options
                    .into_iter()
                    .map(ChatSuggestion::plain)
                    .collect(),
            };
            if needs_server {
                // `ClientSuggestionProvider.customSuggestion`.
                self.pending_suggestions_id += 1;
                let request = value[..cursor].to_owned();
                self.outgoing_request = Some((self.pending_suggestions_id as u32, request.clone()));
                self.pending_suggestions = Some(PendingSuggestions::Awaiting { request, local });
            } else {
                self.pending_suggestions = Some(PendingSuggestions::Done(local));
                self.update_usage_info(Some(tree));
            }
        } else if !java_is_blank(&value) {
            // Eternal: vanilla completes non-blank messages from the server's
            // `ClientboundCustomChatCompletions` entries.
            let typed = &value[..cursor.min(value.len())];
            let start = last_word_index(typed);
            let list = eternal_game::world::server_state::matching_completions(
                &self.custom_completions,
                &typed[start..],
            )
            .into_iter()
            .map(|text| ChatSuggestion::plain(text.to_owned()))
            .collect();
            self.pending_suggestions = Some(PendingSuggestions::Done(SuggestionSet {
                range: start..typed.len(),
                list,
            }));
            self.update_usage_info(None);
            if !self.messages_allowed() {
                self.command_usage
                    .push(restricted_line("chat_screen.messages_not_allowed"));
            }
        } else {
            self.pending_suggestions = None;
        }
    }

    /// Vanilla `updateUsageInfo`, run once completions finish: the parse's
    /// errors or usage at the caret, then any restriction lines.
    pub(super) fn update_usage_info(&mut self, tree: Option<&CommandTree>) {
        if let Some(tree) = tree
            && let Some(parse) = &self.current_parse
            && let Some(PendingSuggestions::Done(set)) = &self.pending_suggestions
        {
            let value = self.input.value();
            let usage = tree.usage(
                parse,
                self.input.cursor().saturating_sub(1),
                set.list.is_empty(),
            );
            self.command_usage = usage
                .lines
                .iter()
                .map(|line| match line {
                    UsageLine::Usage(text) => {
                        vec![TextSpan::new(text.clone(), common::rgb(0xaaaaaa))]
                    }
                    UsageLine::Error(error) => {
                        format_component_spans(&syntax_error_component(value, error), common::WHITE)
                    }
                })
                .collect();
            if !self.commands_allowed() {
                self.command_usage
                    .push(restricted_line("chat_screen.commands_not_allowed"));
            }
            if parse.is_message() && !self.messages_allowed() {
                self.command_usage
                    .push(restricted_line("chat_screen.messages_not_allowed"));
            }
            self.command_usage_start = Some(usage.start + 1);
        }
        self.hide_suggestions();
        if self.allow_suggestions && self.options.auto_suggestions {
            self.show_suggestions();
        }
    }

    /// Vanilla `CommandSuggestions.showSuggestions`: list the finished
    /// completions, if any.
    pub(super) fn show_suggestions(&mut self) {
        let Some(PendingSuggestions::Done(set)) = &self.pending_suggestions else {
            return;
        };
        if set.list.is_empty() {
            return;
        }
        let value = self.input.value();
        let partial = &value[..self.input.cursor()];
        let last_word = partial[last_word_index(partial)..].to_lowercase();
        self.suggestions = sort_suggestions_with_partial_first(set.list.clone(), &last_word);
        self.suggest_range = set.range.clone();
        self.suggest_original = value.to_owned();
        self.suggest_offset = 0;
        self.tab_cycles = false;
        self.last_suggestion_cursor = None;
        self.select_suggestion(0);
    }

    /// Vanilla `SuggestionsList.select`, wrapping around either end.
    pub(super) fn select_suggestion(&mut self, index: isize) {
        let n = self.suggestions.len() as isize;
        if n > 0 {
            self.suggest_index = index.rem_euclid(n) as usize;
        }
    }

    /// Vanilla `SuggestionsList.cycle`.
    pub(super) fn cycle_suggestion(&mut self, direction: isize) {
        self.select_suggestion(self.suggest_index as isize + direction);
        self.keep_suggestion_visible();
    }

    /// Vanilla `SuggestionsList.useSuggestion`: replace the completed range of
    /// the list's original input, keeping the list open.
    pub(super) fn use_suggestion(
        &mut self,
        inner_w: f32,
        width_fn: &dyn Fn(&str) -> f32,
        tree: Option<&CommandTree>,
    ) {
        let Some(text) = self
            .suggestions
            .get(self.suggest_index)
            .map(|s| s.text.clone())
        else {
            return;
        };
        let Some(applied) = apply_suggestion(&self.suggest_original, &self.suggest_range, &text)
        else {
            return;
        };
        self.keep_suggestions = true;
        self.set_input_value(&applied, inner_w, width_fn, tree);
        let end = self.suggest_range.start + text.len();
        self.input.move_cursor_to(end, false, inner_w, width_fn);
        self.keep_suggestions = false;
        self.tab_cycles = true;
    }

    /// The tab-complete request queued by the last edit, if any: the input up
    /// to the caret, which the response's range indexes into.
    pub fn take_suggestion_request(&mut self) -> Option<(u32, String)> {
        self.outgoing_request.take()
    }

    /// Apply a `ClientboundCommandSuggestions` response. `start` is the
    /// UTF-16 offset into the sent request where the completed range begins;
    /// the range runs to the request's end. Only the latest request's id
    /// matches (vanilla `completeCustomSuggestions`), and an empty answer
    /// leaves the local literals.
    pub fn apply_server_suggestions(
        &mut self,
        id: u32,
        start: usize,
        options: Vec<ChatSuggestion>,
        tree: Option<&CommandTree>,
    ) {
        if id as i32 != self.pending_suggestions_id {
            return;
        }
        self.pending_suggestions_id = -1;
        let Some(PendingSuggestions::Awaiting { request, local }) = &self.pending_suggestions
        else {
            return;
        };
        let set = if options.is_empty() {
            local.clone()
        } else {
            let Some(start) = utf16_offset_to_byte(request, start) else {
                return;
            };
            SuggestionSet {
                range: start..request.len(),
                list: options,
            }
        };
        self.pending_suggestions = Some(PendingSuggestions::Done(set));
        self.update_usage_info(tree);
    }

    /// Vanilla `CommandSuggestions.hasAllowedInput`: what Enter may send under
    /// the chat visibility's restrictions.
    pub(super) fn has_allowed_input(&self) -> bool {
        let value = self.input.value();
        let (is_command, is_message) = if value.starts_with('/') {
            (
                true,
                self.current_parse
                    .as_ref()
                    .is_some_and(CommandParse::is_message),
            )
        } else {
            (false, !java_is_blank(value))
        };
        !(is_message && !self.messages_allowed()) && (!is_command || self.commands_allowed())
    }

    /// Eternal: a line a plugin sends, made what the chat box could send:
    /// its characters (`StringUtil.isAllowedChatCharacter`, as the box
    /// filters typing), normalised and cut to 256, and held back under chat
    /// visibilities that wouldn't send it. A `§` got the player kicked; a
    /// message sent while Hidden was dropped by the server after the client
    /// had counted it, breaking the signed-chat chain until rejoining.
    pub fn plugin_line(&self, line: &str) -> Option<String> {
        let typed: String = line
            .chars()
            .filter(|&c| crate::ui::text_edit::is_allowed_chat_character(c))
            .collect();
        let line = normalize_chat_message(&typed);
        let allowed = if line.starts_with('/') {
            self.commands_allowed()
        } else {
            self.messages_allowed()
        };
        (allowed && !line.is_empty()).then_some(line)
    }

    /// Vanilla `ChatAbilities.canSendMessages`.
    pub(super) fn messages_allowed(&self) -> bool {
        self.options.visibility == ChatVisibilitySetting::Full
    }

    /// Vanilla `ChatAbilities.canSendCommands`.
    pub(super) fn commands_allowed(&self) -> bool {
        self.options.visibility != ChatVisibilitySetting::Hidden
    }
}
