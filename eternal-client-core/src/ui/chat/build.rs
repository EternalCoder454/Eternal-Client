//! Drawing chat: messages, input, suggestions, usage and modal prompts.

#[allow(unused_imports)]
use super::*;

impl ChatState {
    pub fn build(
        &mut self,
        elements: &mut Vec<MenuElement>,
        context: ChatBuildContext<'_>,
    ) -> Option<ChatUiAction> {
        let ChatBuildContext {
            screen_w,
            screen_h,
            gui_scale: gs,
            cursor,
            clicked,
            right_clicked,
            shift,
            covered,
            command_tree,
            advanced_item_tooltips,
            key_bindings,
            text_width_fn,
            spans_width_fn,
        } = context;
        self.tick();
        self.hit_regions.clear();
        self.suggestion_regions.clear();
        self.queue_region = None;
        // Under a modal (or a dialog) the chat draws as Hud's unfocused
        // background layer.
        let focused = self.is_focused() && !covered;
        let chat_scale = self.options.scale.clamp(0.0, 1.0);
        // Vanilla `pose.scale(0, 0)` collapses every message, tag, queue and
        // restricted-prompt draw (and their click targets) at Chat Text
        // Size 0; the input box is drawn outside that pose.
        let hud_visible = chat_scale > 0.0;
        let chat_width = self.options.wrap_width_px();
        let render_width = self.options.render_width_px();
        let chat_fs = common::FONT_SIZE * gs * chat_scale;
        let unit = gs * chat_scale;
        let entry_height = self.options.line_height();
        let lh = entry_height * unit;
        let text_opacity = self.options.effective_text_opacity();
        let spacing = self.options.line_spacing.clamp(0.0, 1.0);
        let text_baseline_offset = (8.0 * (spacing + 1.0) - 4.0 * spacing).round();
        // Vanilla translates x by 4 inside the scaled pose, so the -4
        // background start lands on screen x=0 at every chat scale.
        let origin = CHAT_X * unit;
        let bg_w = (render_width + 12.0) * unit;
        let screen_gui_h = screen_h / gs;
        // Eternal: Hotbar Height lifts the history with the hotbar.
        let chat_bottom = ((screen_gui_h - BOTTOM_MARGIN - crate::ui::raised::lift()) / chat_scale)
            .floor()
            * unit;
        let now = Instant::now();
        // Wrap in gui units (gui scale 1), measuring styled runs: vanilla
        // wraps before scaling, and bold/fonts move its wrap points.
        let width0 = |spans: &[TextSpan]| spans_width_fn(spans, common::FONT_SIZE);
        let span_w = |span: &TextSpan| spans_width_fn(std::slice::from_ref(span), chat_fs);

        let lines_per_page = self.lines_per_page();
        let total_lines: usize = self
            .messages
            .iter()
            .filter(|m| self.source_visible(m.source))
            .filter(|m| self.search_shows(m))
            .map(|m| m.wrapped(chat_width, &self.options, &width0).len())
            .sum();
        // Clamp the scroll to the wrapped backlog (vanilla scrollChat clamps
        // against `trimmedMessages`).
        if focused && self.scroll_pos > 0 {
            self.scroll_pos = self
                .scroll_pos
                .min(total_lines.saturating_sub(lines_per_page));
        }

        // Gather the visible wrapped lines newest-first; index 0 is the
        // bottom-most line, `scroll_pos` lines skipped below it. All wrapped
        // lines of a message share its alpha.
        let mut display: Vec<DisplayLine> = Vec::new();
        let mut skipped = 0usize;
        let messages = if hud_visible {
            &self.messages
        } else {
            &VecDeque::new()
        };
        'gather: for (message_id, msg) in messages.iter().rev().enumerate() {
            if !self.source_visible(msg.source) {
                continue;
            }
            let alpha = if focused {
                1.0
            } else {
                line_alpha(now.duration_since(msg.received).as_secs_f32())
            };
            if !focused && alpha <= 1e-5 {
                continue;
            }
            // Eternal: a search shows only the lines holding it.
            if !self.search_shows(msg) {
                continue;
            }
            let wrapped = msg.wrapped(chat_width, &self.options, &width0);
            for (line_index, line) in wrapped.iter().enumerate().rev() {
                if skipped < self.scroll_pos {
                    skipped += 1;
                    continue;
                }
                display.push((
                    line.clone(),
                    alpha,
                    msg.tag.clone(),
                    line_index + 1 == wrapped.len(),
                    message_id,
                ));
                if display.len() >= lines_per_page {
                    break 'gather;
                }
            }
        }

        // Vanilla submits every row background before the text, so glyphs
        // reaching outside their 8px line box (accents, obfuscated) aren't
        // darkened by a neighbouring row's background.
        eternal_gui::group(elements, "history");
        let mut chat_text_elements = Vec::with_capacity(display.len());
        // Eternal: each shown line's sender's face, and whether it's the
        // message's first line, where the face goes.
        let heads: Vec<(Option<String>, bool)> = display
            .iter()
            .enumerate()
            .map(|(i, (_, _, _, _, message_id))| {
                let line = self.messages.iter().rev().nth(*message_id);
                let head = line
                    .filter(|line| line.head_shown(&self.options))
                    .and_then(|line| line.head.uuid().map(str::to_owned));
                let first = display
                    .get(i + 1)
                    .is_none_or(|(_, _, _, end, next_id)| *end || next_id != message_id);
                (head, first)
            })
            .collect();
        let mut copy: Option<usize> = None;
        for (i, (line_spans, alpha, tag, end_of_entry, message_id)) in display.iter().enumerate() {
            let entry_bottom = chat_bottom - (i as f32) * lh;
            let entry_top = entry_bottom - lh;
            // Eternal: a line with a face starts past it.
            let (head, first_line) = &heads[i];
            let origin = if head.is_some() {
                origin + chat_extras::HEAD_INDENT * unit
            } else {
                origin
            };
            if focused && right_clicked && common::hit_test(cursor, [0.0, entry_top, bg_w, lh]) {
                copy = Some(*message_id);
            }
            let bg_a = alpha * self.options.text_background_opacity.clamp(0.0, 1.0);
            if bg_a > 1e-5 {
                push_fill(elements, [0.0, entry_top, bg_w, lh], black(bg_a));
            }
            // Eternal: a line naming you sits on a soft gold tint.
            if self.options.mention_highlight
                && self
                    .messages
                    .iter()
                    .rev()
                    .nth(*message_id)
                    .is_some_and(|line| line.mention)
            {
                let mut tint = chat_mention::HIGHLIGHT;
                tint[3] *= alpha;
                push_fill(elements, [0.0, entry_top, bg_w, lh], tint);
            }
            let text_a = alpha * text_opacity;
            let text_top = entry_bottom - text_baseline_offset * unit;
            if let Some(tag) = tag {
                let mut indicator = tag.indicator_color();
                indicator[3] *= text_a;
                let indicator_rect = [0.0, entry_top, 2.0 * unit, lh];
                push_fill(elements, indicator_rect, indicator);
                // Only the focused (chat open) access shows tag tooltips.
                if focused && common::hit_test(cursor, indicator_rect) {
                    push_tag_tooltip(elements, tag, cursor, screen_w, screen_h, gs, &width0);
                }
            }

            push_hit_regions(
                &mut self.hit_regions,
                line_spans,
                origin,
                entry_top,
                lh,
                &span_w,
            );

            // Vanilla `handleTagIcon`: the background access draws no icon.
            if focused && let Some(tag @ ChatMessageTag::Modified { .. }) = tag {
                // The 9x9 icon's top sits one pixel above the text top; its
                // hover box runs down to the text bottom (9x10).
                let line_width = spans_width_fn(line_spans, chat_fs);
                let icon_rect = [
                    origin + line_width + 4.0 * unit,
                    text_top - unit,
                    9.0 * unit,
                    9.0 * unit,
                ];
                let hover_rect = [icon_rect[0], icon_rect[1], icon_rect[2], 10.0 * unit];
                let icon_hovered = common::hit_test(cursor, hover_rect);
                let message_hovered = *end_of_entry
                    && display.iter().enumerate().any(
                        |(line_idx, (other_spans, _, _, _, other_message_id))| {
                            if other_message_id != message_id {
                                return false;
                            }
                            let top = chat_bottom - line_idx as f32 * lh - lh;
                            let width = spans_width_fn(other_spans, chat_fs);
                            common::hit_test(cursor, [origin, top, width, lh])
                        },
                    );
                if icon_hovered || message_hovered {
                    elements.push(MenuElement::Image {
                        x: icon_rect[0],
                        y: icon_rect[1],
                        w: icon_rect[2],
                        h: icon_rect[3],
                        sprite: SpriteId::ChatModified,
                        tint: common::WHITE,
                    });
                }
                if icon_hovered {
                    push_tag_tooltip(elements, tag, cursor, screen_w, screen_h, gs, &width0);
                }
            }

            if let (Some(uuid), true) = (head, first_line) {
                chat_text_elements.push(MenuElement::SkinFace {
                    x: origin - chat_extras::HEAD_INDENT * unit,
                    y: text_top,
                    size: 8.0 * unit,
                    uuid: uuid.clone(),
                    tint: [1.0, 1.0, 1.0, text_a],
                });
            }
            chat_text_elements.push(MenuElement::McText {
                x: origin,
                y: text_top,
                spans: with_alpha(line_spans, text_a),
                scale: chat_fs,
                centered: false,
                shadow: true,
            });
        }
        elements.extend(chat_text_elements);
        // Eternal: a right-click copied a line.
        if let Some(line) = copy.and_then(|id| self.messages.iter().rev().nth(id)) {
            common::set_clipboard(&chat_extras::plain(&line.spans));
            self.copied = Some((now, cursor));
        }
        if let Some((at, (x, y))) = self.copied {
            if now.duration_since(at).as_secs_f32() < chat_extras::COPIED_SECS {
                elements.push(MenuElement::Text {
                    x: x + 8.0 * gs,
                    y: y - 10.0 * gs,
                    text: chat_extras::COPIED.into(),
                    scale: common::FONT_SIZE * gs,
                    color: [0.333, 1.0, 0.333, 1.0],
                    centered: false,
                });
            } else {
                self.copied = None;
            }
        }

        eternal_gui::group(elements, "restricted");
        if hud_visible && focused && self.options.visibility != ChatVisibilitySetting::Full {
            let restricted_y = chat_bottom - (display.len() as f32 + 1.0) * lh;
            push_fill(
                elements,
                [2.0 * unit, restricted_y, (render_width + 10.0) * unit, lh],
                black(self.options.text_background_opacity),
            );
            let mut restricted = colored(
                Component::translate("chat_screen.restricted", Vec::new()),
                0xff5555,
            );
            restricted.style.underlined = Some(true);
            restricted.style.click_event = Some(ClickEvent::Custom {
                id: GO_TO_RESTRICTIONS_SCREEN.to_owned(),
                payload: None,
            });
            let mut restricted_spans = format_component_spans(&restricted, common::WHITE);
            // Vanilla clips an overlong prompt and adds the full text as a
            // hover tooltip (`RESTRICTED_CHAT_MESSAGE_WITH_HOVER`).
            if width0(&restricted_spans) > render_width {
                restricted.style.hover_event = Some(HoverEvent::Text(Box::new(
                    Component::translate("chat_screen.restricted", Vec::new()),
                )));
                restricted_spans = clip_spans(
                    &format_component_spans(&restricted, common::WHITE),
                    render_width,
                    &width0,
                );
            }
            push_hit_regions(
                &mut self.hit_regions,
                &restricted_spans,
                origin,
                restricted_y,
                lh,
                &span_w,
            );
            elements.push(MenuElement::McText {
                x: origin,
                y: restricted_y + (entry_height - text_baseline_offset - 1.0) * unit,
                spans: with_alpha(&restricted_spans, text_opacity),
                scale: chat_fs,
                centered: false,
                shadow: true,
            });
        }

        eternal_gui::group(elements, "queue");
        if hud_visible && !self.delayed_messages.is_empty() {
            let queue_count = self.delayed_messages.len();
            push_fill(
                elements,
                [
                    2.0 * unit,
                    chat_bottom,
                    (render_width + 6.0) * unit,
                    9.0 * unit,
                ],
                black(self.options.text_background_opacity),
            );
            let queue_component = Component::translate(
                "chat.queue",
                vec![Argument::Number(queue_count.to_string())],
            );
            let queue_spans = format_component_spans(&queue_component, common::WHITE);
            let text_y = chat_bottom + unit;
            // Only the queue text's glyphs carry the expand click and tooltip
            // (vanilla `QUEUE_EXPAND_TEXT_STYLE`), not the rest of the bar.
            let queue_rect = [
                origin,
                text_y,
                spans_width_fn(&queue_spans, chat_fs),
                common::FONT_SIZE * unit,
            ];
            self.queue_region = Some(queue_rect);
            elements.push(MenuElement::McText {
                x: origin,
                y: text_y,
                spans: with_alpha(&queue_spans, 0.5 * text_opacity),
                scale: chat_fs,
                centered: false,
                shadow: true,
            });
            if focused && common::hit_test(cursor, queue_rect) {
                let tooltip = Component::translate("chat.queue.tooltip", Vec::new());
                push_hover_tooltip(
                    elements,
                    &HoverEvent::Text(Box::new(tooltip)),
                    cursor,
                    screen_w,
                    screen_h,
                    gs,
                    advanced_item_tooltips,
                    key_bindings,
                    &width0,
                );
            }
        }

        eternal_gui::group(elements, "scrollbar");
        if focused && total_lines > lines_per_page && !display.is_empty() {
            // Vanilla sizes the bar in whole gui units with integer division,
            // so a long backlog can round its height down to nothing.
            let entry_units = entry_height as usize;
            let chat_height = display.len() * entry_units;
            let virtual_height = total_lines * entry_units;
            let offset = (self.scroll_pos * chat_height / total_lines) as f32 * unit;
            let bar_h = (chat_height * chat_height / virtual_height) as f32 * unit;
            let bar_bottom = chat_bottom - offset;
            let bar_top = bar_bottom - bar_h;
            let x = origin + (render_width + 4.0) * unit;
            let color = if self.new_message_since_scroll {
                common::rgb(0xcc3333)
            } else {
                common::rgb(0x3333aa)
            };
            let alpha = if offset > chat_bottom { 170.0 } else { 96.0 } / 255.0;
            push_fill(
                elements,
                [x, bar_top, 2.0 * unit, bar_h],
                [color[0], color[1], color[2], alpha],
            );
            push_fill(
                elements,
                [x + unit, bar_top, unit, bar_h],
                [0.8, 0.8, 0.8, alpha],
            );
        }

        eternal_gui::group(elements, "input");
        if focused {
            let ui_fs = common::FONT_SIZE * gs;
            let input_h = INPUT_HEIGHT * gs;
            // Vanilla pins the input as a full-width bar at the very bottom of
            // the screen: fill(2, height-14, width-2, height-2).
            let bar_y = screen_h - 14.0 * gs;
            let text_y = bar_y + (input_h - ui_fs) / 2.0;
            push_fill(
                elements,
                [2.0 * gs, bar_y, screen_w - 4.0 * gs, input_h],
                black(INPUT_BG_ALPHA),
            );
            // Eternal: while searching, a note says so above the input.
            if self.search_draft.is_some() {
                let hint_w = text_width_fn(chat_extras::SEARCH_HINT, ui_fs);
                push_fill(
                    elements,
                    [2.0 * gs, bar_y - input_h, hint_w + 4.0 * gs, input_h],
                    black(INPUT_BG_ALPHA),
                );
                elements.push(MenuElement::Text {
                    x: INPUT_X * gs,
                    y: bar_y - input_h + (input_h - ui_fs) / 2.0,
                    text: chat_extras::SEARCH_HINT.into(),
                    scale: ui_fs,
                    color: [1.0, 1.0, 0.333, 1.0],
                    centered: false,
                });
            }

            // ChatScreen's EditBox is independent of ChatComponent scale:
            // x=4, y=height-12, width=screenWidth-4 in GUI coordinates.
            let text_x = INPUT_X * gs;
            let inner_w = screen_w - text_x;
            let wf = |s: &str| text_width_fn(s, ui_fs);
            if let Some(text) = self.pending_suggestion.take() {
                self.set_input_value(&text, inner_w, &wf, command_tree);
            }
            let info = self.input.render_info(inner_w, true, &wf);
            let shown = &self.input.value()[info.display_start..info.display_end];

            // EditBox formatters, first match wins: ChatScreen's restored
            // draft (grey italic), then CommandSuggestions' Brigadier colours;
            // ordinary messages stay unformatted.
            let all_spans = if self.is_restored_draft {
                let mut draft = TextSpan::new(self.input.value().to_owned(), common::rgb(0xaaaaaa));
                draft.italic = true;
                Some(vec![draft])
            } else {
                self.current_parse
                    .as_ref()
                    .filter(|parse| Some(parse.input()) == self.input.value().strip_prefix('/'))
                    .map(|parse| command_input_spans(self.input.value(), parse.tokens()))
            };
            let visible_spans =
                all_spans.map(|spans| slice_spans(&spans, info.display_start, info.display_end));
            let ghost = self.ghost_suffix();
            common::push_field_text(
                elements,
                &info,
                shown,
                visible_spans.as_deref(),
                text_x,
                text_y,
                ui_fs,
                gs,
                gs,
                CARET_COLOR,
                ghost.as_deref().map(|g| (g, GHOST_TEXT)),
                &wf,
            );

            let gui_w = |s: &str| text_width_fn(s, ui_fs) / gs;
            eternal_gui::group(elements, "suggestions");
            if !self.suggestions.is_empty() {
                self.push_suggestion_list(elements, cursor, screen_w, screen_h, gs, &gui_w);
            } else {
                self.push_usage(elements, screen_w, screen_h, gs, &gui_w, &|spans| {
                    spans_width_fn(spans, ui_fs) / gs
                });
            }

            eternal_gui::group(elements, "tooltip");
            if let Some(style) = self.style_at(cursor)
                && let Some(hover) = &style.hover_event
            {
                push_hover_tooltip(
                    elements,
                    hover,
                    cursor,
                    screen_w,
                    screen_h,
                    gs,
                    advanced_item_tooltips,
                    key_bindings,
                    &width0,
                );
            }

            if clicked {
                return self.handle_click(cursor, shift, inner_w, &wf, command_tree);
            }
        }

        None
    }

    /// The showing list's rectangle in GUI units: vanilla `showSuggestions`
    /// places it at the completed range's screen x, clamped on screen, and
    /// the `SuggestionsList` constructor anchors it above the input.
    pub(super) fn suggestion_rect(
        &self,
        screen_w: f32,
        screen_h: f32,
        gui_w: &dyn Fn(&str) -> f32,
    ) -> [f32; 4] {
        let max_w = self
            .suggestions
            .iter()
            .map(|s| gui_w(&s.text))
            .fold(0.0_f32, f32::max);
        let x = input_screen_x(
            &self.suggest_original,
            self.suggest_range.start,
            max_w,
            screen_w,
            gui_w,
        );
        let height = self.suggestion_window().0 as f32 * SUGGEST_ROW_H;
        // The unbordered input shifts the list one left.
        [x - 1.0, screen_h - 12.0 - 3.0 - height, max_w + 1.0, height]
    }

    /// Vanilla `SuggestionsList.extractRenderState`: hovering selects only
    /// when the mouse moved, and the selected entry's tooltip shows while
    /// any row is hovered.
    pub(super) fn push_suggestion_list(
        &mut self,
        elements: &mut Vec<MenuElement>,
        cursor: (f32, f32),
        screen_w: f32,
        screen_h: f32,
        gs: f32,
        gui_w: &dyn Fn(&str) -> f32,
    ) {
        let (limit, max_offset) = self.suggestion_window();
        self.suggest_offset = self.suggest_offset.min(max_offset);
        let offset = self.suggest_offset;
        let [x, y, w, h] = self.suggestion_rect(screen_w / gs, screen_h / gs, gui_w);
        let fill = |elements: &mut Vec<MenuElement>, rect: [f32; 4], color| {
            push_fill(elements, rect.map(|v| v * gs), color);
        };
        let bg = black(SUGGEST_BG_ALPHA);
        let mouse = ((cursor.0 / gs).floor(), (cursor.1 / gs).floor());
        let mouse_moved = self.last_suggestion_cursor != Some(mouse);
        self.last_suggestion_cursor = Some(mouse);

        // Dotted edges mark entries scrolled out above or below.
        let has_previous = offset > 0;
        let has_next = offset < max_offset;
        if has_previous || has_next {
            fill(elements, [x, y - 1.0, w, 1.0], bg);
            fill(elements, [x, y + h, w, 1.0], bg);
            for (dotted, edge_y) in [(has_previous, y - 1.0), (has_next, y + h)] {
                if dotted {
                    for dot in (0..w as usize).step_by(2) {
                        fill(elements, [x + dot as f32, edge_y, 1.0, 1.0], common::WHITE);
                    }
                }
            }
        }

        let mut hovered = false;
        for row in 0..limit {
            let index = row + offset;
            let row_y = y + row as f32 * SUGGEST_ROW_H;
            let row_rect = [x, row_y, w, SUGGEST_ROW_H];
            fill(elements, row_rect, bg);
            self.suggestion_regions
                .push((index, row_rect.map(|v| v * gs)));
            if mouse.0 > x && mouse.0 < x + w && mouse.1 > row_y && mouse.1 < row_y + SUGGEST_ROW_H
            {
                if mouse_moved {
                    self.select_suggestion(index as isize);
                }
                hovered = true;
            }
            elements.push(MenuElement::Text {
                x: (x + 1.0) * gs,
                y: (row_y + 2.0) * gs,
                text: self.suggestions[index].text.clone(),
                scale: common::FONT_SIZE * gs,
                color: if index == self.suggest_index {
                    SUGGEST_SELECTED
                } else {
                    SUGGEST_TEXT
                },
                centered: false,
            });
        }
        if hovered && let Some(tooltip) = &self.suggestions[self.suggest_index].tooltip {
            let lines = component_tooltip_lines(tooltip);
            common::push_tooltip_lines(elements, cursor, screen_w, screen_h, gs, lines);
        }
    }

    /// Vanilla `CommandSuggestions.extractUsage` over the lines
    /// `updateCommandInfo`/`updateUsageInfo` collected.
    pub(super) fn push_usage(
        &self,
        elements: &mut Vec<MenuElement>,
        screen_w: f32,
        screen_h: f32,
        gs: f32,
        gui_w: &dyn Fn(&str) -> f32,
        spans_w: &dyn Fn(&[TextSpan]) -> f32,
    ) {
        let lines = &self.command_usage;
        if lines.is_empty() {
            return;
        }
        let width = lines
            .iter()
            .map(|line| spans_w(line))
            .fold(0.0_f32, f32::max);
        let x = self.command_usage_start.map_or(0.0, |start| {
            input_screen_x(self.input.value(), start, width, screen_w / gs, gui_w)
        });
        for (index, spans) in lines.iter().enumerate() {
            let y = screen_h / gs - 27.0 - SUGGEST_ROW_H * index as f32;
            push_fill(
                elements,
                [x - 1.0, y, width + 2.0, SUGGEST_ROW_H].map(|v| v * gs),
                black(SUGGEST_BG_ALPHA),
            );
            elements.push(MenuElement::McText {
                x: x * gs,
                y: (y + 2.0) * gs,
                spans: spans.clone(),
                scale: common::FONT_SIZE * gs,
                centered: false,
                shadow: true,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_modal_prompt(
        &mut self,
        elements: &mut Vec<MenuElement>,
        screen_w: f32,
        screen_h: f32,
        gs: f32,
        cursor: (f32, f32),
        clicked: bool,
        spans_width_fn: &dyn Fn(&[TextSpan], f32) -> f32,
    ) -> Option<ChatUiAction> {
        let modal = self.modal.clone()?;
        let was_drawn = !self.modal_buttons.is_empty();
        let width0 = |spans: &[TextSpan]| spans_width_fn(spans, common::FONT_SIZE);
        self.modal_buttons = modal
            .confirm_screen()
            .push(elements, cursor, screen_w, screen_h, gs, &width0);
        if !clicked || !was_drawn {
            return None;
        }
        let pressed = self
            .modal_buttons
            .iter()
            .position(|rect| common::hit_test(cursor, *rect))?;
        self.close_modal();
        match modal {
            ChatModal::Link { url } => match pressed {
                0 => Some(ChatUiAction::OpenUrl(url)),
                1 => {
                    common::set_clipboard(&url);
                    None
                }
                _ => None,
            },
            ChatModal::Command(pending) if pressed == 0 => match pending.kind {
                CommandConfirmationKind::SignatureRequired => {
                    common::set_clipboard(&format!("/{}", pending.command));
                    None
                }
                CommandConfirmationKind::PermissionsRequired
                | CommandConfirmationKind::ParseErrors => {
                    Some(ChatUiAction::RunCommandUnsigned(pending.command))
                }
            },
            ChatModal::Command(_) => None,
        }
    }
}
