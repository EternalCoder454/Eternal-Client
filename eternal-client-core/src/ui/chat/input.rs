//! Key input, clicks and hover.

#[allow(unused_imports)]
use super::*;

impl ChatState {
    #[allow(clippy::too_many_arguments)]
    pub fn handle_key_input(
        &mut self,
        events: &[TextInputEvent],
        enter: bool,
        tab: bool,
        shift: bool,
        up: bool,
        down: bool,
        page_up: bool,
        page_down: bool,
        inner_w: f32,
        width_fn: &dyn Fn(&str) -> f32,
        tree: Option<&CommandTree>,
    ) -> Option<String> {
        if !self.open {
            return None;
        }
        if std::mem::take(&mut self.end_search) && self.search_draft.is_some() {
            self.toggle_search(inner_w, width_fn);
        }

        // Up/Down cycle the suggestion list when it's showing, else recall
        // sent-message history (vanilla CommandSuggestions gets keys first).
        if up || down {
            let direction = if up { -1 } else { 1 };
            if !self.suggestions.is_empty() {
                self.cycle_suggestion(direction);
                self.tab_cycles = false;
            } else if self.search_draft.is_none() {
                // Eternal: sent messages don't fill a search.
                self.move_in_history(direction as i32, inner_w, width_fn, tree);
            }
        }
        let lines_per_page = self.lines_per_page();
        if page_up {
            self.scroll_chat(lines_per_page as i32 - 1);
        }
        if page_down {
            self.scroll_chat(-(lines_per_page as i32 - 1));
        }

        let mut clipboard = SystemClipboard;
        for ev in events {
            // Eternal: Ctrl+F starts or stops searching the backlog.
            if let TextInputEvent::Key {
                code: winit::keyboard::KeyCode::KeyF,
                mods,
            } = ev
                && mods.ctrl
            {
                self.toggle_search(inner_w, width_fn);
                continue;
            }
            if self.is_restored_draft
                && matches!(
                    ev,
                    TextInputEvent::Key {
                        code: winit::keyboard::KeyCode::Backspace,
                        ..
                    }
                )
            {
                self.set_input_value("", inner_w, width_fn, tree);
                continue;
            }
            let before = self.input.value().to_owned();
            self.input.handle(ev, &mut clipboard, inner_w, width_fn);
            // Eternal: a search query asks the server for nothing.
            if self.input.value() != before && self.search_draft.is_none() {
                self.on_edited(tree);
            } else if self.input.value() != before {
                self.scroll_pos = 0;
            }
        }

        // Tab uses the highlighted entry of a showing list, cycling first
        // once a Tab has applied one; without a list it only shows it.
        if tab {
            if self.suggestions.is_empty() {
                self.show_suggestions();
            } else {
                if self.tab_cycles {
                    self.cycle_suggestion(if shift { -1 } else { 1 });
                }
                self.use_suggestion(inner_w, width_fn, tree);
            }
            return None;
        }

        if enter {
            // Eternal: Enter ends a search rather than sending it.
            if self.search_draft.is_some() {
                self.toggle_search(inner_w, width_fn);
                return None;
            }
            if !self.has_allowed_input() {
                return None;
            }
            let normalized = normalize_chat_message(self.input.value());
            let message = (!normalized.is_empty()).then(|| {
                self.add_recent_chat(&normalized);
                normalized
            });
            if self.in_bed {
                // `closeOnSubmit=false`: `setValue("")`, then
                // `resetChatScroll`.
                self.set_input_value("", inner_w, width_fn, tree);
                self.reset_chat_scroll();
            } else {
                self.close(ChatExitReason::Done);
            }
            return message;
        }

        None
    }

    /// The grey inline completion: the rest of the selected entry applied to
    /// the list's original input, past the current value. Vanilla
    /// `CommandSuggestions.calculateSuggestionSuffix`, drawn only with the
    /// caret at the end.
    pub(super) fn ghost_suffix(&self) -> Option<String> {
        if !self.input.cursor_at_end() {
            return None;
        }
        let selected = self.suggestions.get(self.suggest_index)?;
        let applied =
            apply_suggestion(&self.suggest_original, &self.suggest_range, &selected.text)?;
        let suffix = applied.strip_prefix(self.input.value())?;
        (!suffix.is_empty()).then(|| suffix.to_owned())
    }

    pub(super) fn style_at(&self, cursor: (f32, f32)) -> Option<Arc<ResolvedStyle>> {
        style_at(&self.hit_regions, cursor)
    }

    /// Whether the pointing-hand cursor applies: a hovered button
    /// (`AbstractWidget`), click-event text, or insertion text while Shift
    /// is held (`DrawingFocusedGraphicsAccess.changeCursorOnInsertions`).
    pub fn hovering_clickable(&self, cursor: (f32, f32), shift: bool) -> bool {
        if !self.open {
            return false;
        }
        if self.modal.is_some() {
            return self
                .modal_buttons
                .iter()
                .any(|rect| common::hit_test(cursor, *rect));
        }
        if self
            .queue_region
            .is_some_and(|rect| common::hit_test(cursor, rect))
            || self.suggestion_at(cursor).is_some()
        {
            return true;
        }
        self.style_at(cursor).is_some_and(|style| {
            style.click_event.is_some() || (shift && style.insertion.is_some())
        })
    }

    pub(super) fn handle_click(
        &mut self,
        cursor: (f32, f32),
        shift: bool,
        inner_w: f32,
        width_fn: &dyn Fn(&str) -> f32,
        tree: Option<&CommandTree>,
    ) -> Option<ChatUiAction> {
        if self.has_pending_modal_prompt() {
            return None;
        }

        if self
            .queue_region
            .is_some_and(|rect| common::hit_test(cursor, rect))
        {
            self.accept_next_delayed_message();
            return None;
        }

        if let Some(index) = self.suggestion_at(cursor) {
            self.select_suggestion(index as isize);
            self.use_suggestion(inner_w, width_fn, tree);
            return None;
        }

        let style = self.style_at(cursor)?;
        if shift {
            if let Some(insertion) = &style.insertion {
                self.input.insert_text(insertion, inner_w, width_fn);
                self.on_edited(tree);
            }
            return None;
        }

        match style.click_event.as_ref()? {
            ClickEvent::OpenUrl(url) => self.request_open_url(url.clone()),
            ClickEvent::RunCommand(command) => Some(ChatUiAction::RunCommand(command.clone())),
            ClickEvent::SuggestCommand(command) => {
                self.set_input_value(command, inner_w, width_fn, tree);
                None
            }
            ClickEvent::CopyToClipboard(value) => {
                common::set_clipboard(value);
                None
            }
            ClickEvent::ShowDialog(dialog) => Some(ChatUiAction::ShowDialog(dialog.clone())),
            ClickEvent::Custom { id, payload } => match normalize_identifier(id).as_str() {
                QUEUE_EXPAND_ID => {
                    self.accept_next_delayed_message();
                    None
                }
                // TODO: vanilla opens RestrictionsScreen (ChatScreen.java:250).
                GO_TO_RESTRICTIONS_SCREEN => Some(ChatUiAction::OpenChatSettings),
                _ => Some(ChatUiAction::Custom {
                    id: id.clone(),
                    payload: payload.clone(),
                }),
            },
            ClickEvent::ChangePage(_) => None,
        }
    }
}
