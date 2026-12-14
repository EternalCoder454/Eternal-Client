//! The game log: the game's output as it runs, in the manner of Prism
//! Launcher's log page but quieter. A monospace list coloured by level,
//! with one slim toolbar: search (with a match count), level chips, the
//! autoscroll, wrap and time toggles, copy and clear.
//!
//! What the list holds (folded repeats, collapsible stack traces) is
//! [`crate::log_rows`]; the search is [`crate::log_search`]; colours are the
//! theme's.

use std::collections::HashMap;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, ClipboardItem, Context, Div, ElementId, EventEmitter, FocusHandle,
    FontWeight, HighlightStyle, KeyDownEvent, ListAlignment, ListOffset, ListState, MouseButton,
    SharedString, Stateful, StyledText, Window, div, list, px, rgb,
};

use crate::assets::{DISPLAY_FONT_FAMILY, MONO_FONT_FAMILY};
use crate::capture::Exit;
use crate::game;
use crate::log_line::{self, Level, LogBuffer, LogLine, Source};
use crate::log_rows::{Edit, LEVELS, Row, Rows, level_index};
use crate::log_search::Search;
use crate::log_style::{label_colour, level_colour, short_level, short_target};
use crate::theme::{
    ACCENT, ACCENT_HOVER, BACKGROUND, BUTTON, BUTTON_HOVER, DANGER, DANGER_BACKGROUND, ERROR_TEXT,
    FAINT, HEADER, MUTED, PANEL, RADIUS, SEPARATOR, SUCCESS, TEXT, TIME, WARNING, alpha, border,
    hover_wash, solid,
};

const FONT_SIZE: f32 = 12.5;
const LINE_HEIGHT: f32 = 20.;
/// JetBrains Mono's advance is 600 of its 1000 units per em.
const CHAR_WIDTH: f32 = FONT_SIZE * 0.6;
/// The time column fits `06:29:01.123`.
const TIME_WIDTH: f32 = CHAR_WIDTH * 12. + 10.;
const LEVEL_WIDTH: f32 = CHAR_WIDTH * 3. + 12.;
/// The caret column, and how far a child is indented past its parent.
const CARET_WIDTH: f32 = 18.;
const CHILD_INDENT: f32 = 14.;
const ROW_PADDING: f32 = 12.;

/// Chips for the levels; Debug covers Trace too.
const FILTERS: [(Level, &str); LEVELS] = [
    (Level::Error, "Error"),
    (Level::Warn, "Warn"),
    (Level::Info, "Info"),
    (Level::Debug, "Debug"),
];

enum Run {
    Idle,
    Starting,
    Running,
    Exited(Exit),
}

pub enum LogViewEvent {
    Close,
    Play,
}

pub struct LogView {
    buffer: LogBuffer,
    rows: Rows,
    list: ListState,
    search: Search,
    search_focus: FocusHandle,
    focus: FocusHandle,
    levels: [bool; LEVELS],
    /// Lines of each level seen since the game started.
    counts: [u64; LEVELS],
    autoscroll: bool,
    wrap: bool,
    times: bool,
    run: Run,
    /// Lines dropped to keep within [`log_line::MAX_LINES`].
    trimmed: u64,
    /// The widest line, in characters, for scrolling sideways with wrapping
    /// off.
    widest: usize,
    /// Rows selected, as the first and last line's numbers.
    selected: Option<(u64, u64)>,
    anchor: Option<u64>,
    /// Lines that came in while scrolled up.
    unseen: usize,
    copied: bool,
}

impl EventEmitter<LogViewEvent> for LogView {}

impl LogView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_cap(log_line::MAX_LINES, cx)
    }

    /// A log that keeps at most `cap` lines.
    fn with_cap(cap: usize, cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(400.));
        list.set_follow_mode(gpui::FollowMode::Tail);
        // Repaint as it scrolls, for the jump pill, and once more after the
        // list has laid out: reaching the end resumes following then.
        let view = cx.weak_entity();
        list.set_scroll_handler(move |_, window, cx| {
            let _ = view.update(cx, |_, cx| cx.notify());
            let view = view.clone();
            window.on_next_frame(move |_, cx| {
                let _ = view.update(cx, |_, cx| cx.notify());
            });
        });
        Self {
            buffer: LogBuffer::new(cap),
            rows: Rows::new([true; LEVELS], HashMap::new()),
            list,
            search: Search::default(),
            search_focus: cx.focus_handle(),
            focus: cx.focus_handle(),
            levels: [true; LEVELS],
            counts: [0; LEVELS],
            autoscroll: true,
            wrap: true,
            times: true,
            run: Run::Idle,
            trimmed: 0,
            widest: 0,
            selected: None,
            anchor: None,
            unseen: 0,
            copied: false,
        }
    }

    /// Whether there's a log to show: a game running, or one that ran.
    pub fn has_log(&self) -> bool {
        !matches!(self.run, Run::Idle) || !self.buffer.is_empty()
    }

    /// A new game is starting: the last one's log goes.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.clear(cx);
        self.run = Run::Starting;
        cx.notify();
    }

    pub fn running(&mut self, cx: &mut Context<Self>) {
        self.run = Run::Running;
        cx.notify();
    }

    /// The game couldn't start after all.
    pub fn failed(&mut self, error: &str, cx: &mut Context<Self>) {
        self.run = Run::Idle;
        self.push_lines(vec![LogLine::note(error, Level::Error)], cx);
    }

    pub fn append(&mut self, lines: Vec<String>, cx: &mut Context<Self>) {
        if lines.is_empty() {
            return;
        }
        let start = self.buffer.end();
        for line in &lines {
            self.buffer.push_raw(line);
        }
        self.show_new(start, cx);
    }

    pub fn finish(&mut self, exit: Exit, cx: &mut Context<Self>) {
        let note = if exit.success {
            LogLine::note(
                &format!("The game exited normally ({}).", exit.description),
                Level::Info,
            )
        } else {
            LogLine::note(
                &format!("The game crashed ({}).", exit.description),
                Level::Error,
            )
        };
        self.run = Run::Exited(exit);
        self.push_lines(vec![note], cx);
    }

    fn push_lines(&mut self, lines: Vec<LogLine>, cx: &mut Context<Self>) {
        let start = self.buffer.end();
        for line in lines {
            self.buffer.push(line);
        }
        self.show_new(start, cx);
    }

    fn splice(&self, edit: Edit) {
        self.list
            .splice(edit.at..edit.at + edit.remove, edit.insert);
    }

    /// Takes in the lines from `start` on, and drops the ones trimmed from
    /// the front.
    fn show_new(&mut self, start: u64, cx: &mut Context<Self>) {
        let first = self.buffer.first();
        self.trimmed = first;
        let gone = self.rows.trim(first);
        if gone > 0 {
            self.list.splice(0..gone, 0);
        }
        self.search.trim(first);
        if self.selected.is_some_and(|(a, _)| a < first) {
            self.selected = None;
            self.anchor = None;
        }
        let was_following = self.following();
        let mut added = 0;
        for seq in start.max(first)..self.buffer.end() {
            let Some(line) = self.buffer.get(seq) else {
                continue;
            };
            if line.level.is_some() {
                self.counts[level_index(line.effective)] += 1;
            }
            let edits = self.rows.push(seq, line, &self.buffer);
            let widest = line.text.chars().count();
            let before = self.rows.len();
            for edit in &edits {
                self.list
                    .splice(edit.at..edit.at + edit.remove, edit.insert);
            }
            if self.rows.len() > before || edits.iter().any(|e| e.insert > e.remove) {
                added += 1;
                // The row for this line, to look at for the search.
                if let Some(row) = self.rows.get(self.rows.index_of(seq))
                    && row.seq == seq
                {
                    self.search.add(seq, &self.buffer);
                }
            }
            self.widest = self.widest.max(widest);
        }
        if !was_following {
            self.unseen += added;
        }
        cx.notify();
    }

    /// Builds the rows afresh (after a filter changed), and goes back to
    /// following the end.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let overrides = self.rows.overrides().clone();
        self.rows = Rows::build(&self.buffer, self.levels, overrides);
        self.widest = self
            .rows
            .iter()
            .filter_map(|r| self.buffer.get(r.seq))
            .map(|l| l.text.chars().count())
            .max()
            .unwrap_or(0);
        self.list.reset(self.rows.len());
        let near = self.search.current_seq().unwrap_or(0);
        self.search.refresh(&self.rows, &self.buffer, near);
        if self.autoscroll {
            self.list.set_follow_mode(gpui::FollowMode::Tail);
        }
        self.unseen = 0;
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.buffer.clear();
        self.rows = Rows::new(self.levels, HashMap::new());
        self.search.refresh(&self.rows, &self.buffer, 0);
        self.trimmed = 0;
        self.widest = 0;
        self.counts = [0; LEVELS];
        self.selected = None;
        self.anchor = None;
        self.unseen = 0;
        self.list.reset(0);
        if self.autoscroll {
            self.list.set_follow_mode(gpui::FollowMode::Tail);
        }
        cx.notify();
    }

    fn filtering(&self) -> bool {
        self.levels.contains(&false)
    }

    // ---- the text of rows, for copying ----

    /// The text of the rows from `from` to `to` (line numbers), including the
    /// lines under a folded parent.
    fn text_of(&self, from: u64, to: u64) -> String {
        let mut text = String::new();
        let mut ix = self.rows.index_of(from);
        while let Some(row) = self.rows.get(ix) {
            if row.seq > to {
                break;
            }
            self.write_row(row, &mut text);
            ix += 1;
        }
        text
    }

    fn write_row(&self, row: &Row, text: &mut String) {
        if let Some(line) = self.buffer.get(row.seq) {
            text.push_str(&line.text);
            text.push('\n');
        }
        if row.count > 1 {
            text.push_str(&format!("(repeated {} more times)\n", row.count - 1));
        }
        if row.folded {
            for k in 1..=u64::from(row.children) {
                if let Some(line) = self.buffer.get(row.latest + k) {
                    text.push_str(&line.text);
                    text.push('\n');
                }
            }
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let text = match self.selected {
            Some((a, b)) => self.text_of(a, b),
            None => {
                let mut all = String::new();
                for row in self.rows.iter() {
                    self.write_row(row, &mut all);
                }
                all
            }
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1400))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn click_row(&mut self, seq: u64, shift: bool, cx: &mut Context<Self>) {
        match (shift, self.anchor) {
            (true, Some(anchor)) => self.selected = Some((anchor.min(seq), anchor.max(seq))),
            _ if self.selected == Some((seq, seq)) => {
                self.selected = None;
                self.anchor = None;
            }
            _ => {
                self.anchor = Some(seq);
                self.selected = Some((seq, seq));
            }
        }
        cx.notify();
    }

    fn toggle_group(&mut self, seq: u64, cx: &mut Context<Self>) {
        let ix = self.rows.index_of(seq);
        if let Some(edit) = self.rows.toggle(ix) {
            self.splice(edit);
            let near = self.search.current_seq().unwrap_or(0);
            self.search.refresh(&self.rows, &self.buffer, near);
            cx.notify();
        }
    }

    // ---- scrolling ----

    fn jump_to_end(&mut self, cx: &mut Context<Self>) {
        self.autoscroll = true;
        self.unseen = 0;
        self.list.set_follow_mode(gpui::FollowMode::Tail);
        self.list.scroll_to_end();
        cx.notify();
    }

    fn set_autoscroll(&mut self, on: bool, cx: &mut Context<Self>) {
        if on {
            self.jump_to_end(cx);
        } else {
            self.autoscroll = false;
            self.list.set_follow_mode(gpui::FollowMode::Normal);
            cx.notify();
        }
    }

    fn following(&self) -> bool {
        self.autoscroll
            && (self.list.is_following_tail() || self.list.is_scrolled_to_end() == Some(true))
    }

    /// For the screenshot test: search for `query`, select row `row` and
    /// open the first fold.
    #[cfg(test)]
    pub fn show_for_shot(&mut self, query: &str, row: usize, cx: &mut Context<Self>) {
        self.search.open = true;
        self.search.query = query.to_string();
        self.search_changed(cx);
        if let Some(r) = self.rows.get(row) {
            self.selected = Some((r.seq, r.seq));
        }
        cx.notify();
    }

    // ---- search ----

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.open = true;
        window.focus(&self.search_focus, cx);
        cx.notify();
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.close();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn search_changed(&mut self, cx: &mut Context<Self>) {
        // Start from what is in view.
        let near = self
            .rows
            .get(self.list.logical_scroll_top().item_ix)
            .map_or(0, |r| r.seq);
        self.search.refresh(&self.rows, &self.buffer, near);
        self.reveal_current();
        cx.notify();
    }

    fn step_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.search.step(forward).is_some() {
            self.reveal_current();
            self.list.set_follow_mode(gpui::FollowMode::Normal);
            self.autoscroll = false;
        }
        cx.notify();
    }

    fn reveal_current(&self) {
        if let Some(seq) = self.search.current_seq() {
            let ix = self.rows.index_of(seq);
            self.list.scroll_to(ListOffset {
                item_ix: ix.saturating_sub(3),
                offset_in_item: px(0.),
            });
            self.list.scroll_to_reveal_item(ix);
        }
    }

    /// The search field: just enough of a text field to type a query.
    fn search_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let m = keystroke.modifiers;
        let command = m.control || m.platform;
        match keystroke.key.as_str() {
            "backspace" if command => self.search.query.clear(),
            "backspace" => {
                self.search.query.pop();
            }
            "escape" => {
                self.close_search(window, cx);
                cx.stop_propagation();
                return;
            }
            "enter" | "f3" => {
                self.step_search(!m.shift, cx);
                cx.stop_propagation();
                return;
            }
            "v" if command => {
                let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
                    return;
                };
                self.search
                    .query
                    .push_str(text.lines().next().unwrap_or_default());
            }
            _ if command || m.alt => return,
            _ => match keystroke.key_char.as_deref() {
                Some(c) if !c.chars().any(char::is_control) => self.search.query.push_str(c),
                _ => return,
            },
        }
        cx.stop_propagation();
        self.search_changed(cx);
    }

    /// Shortcuts while the list has the focus.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = event.keystroke.modifiers;
        let command = m.control || m.platform;
        match event.keystroke.key.as_str() {
            "f" if command => self.open_search(window, cx),
            "c" if command && self.selected.is_some() && !self.search_focus.is_focused(window) => {
                self.copy(cx)
            }
            "a" if command && !self.search_focus.is_focused(window) => {
                if let (Some(a), Some(b)) = (self.rows.get(0), self.rows.iter().last()) {
                    self.selected = Some((a.seq, b.seq));
                    self.anchor = Some(a.seq);
                    cx.notify();
                }
            }
            "f3" => self.step_search(!m.shift, cx),
            "g" if command => self.step_search(!m.shift, cx),
            "escape" if self.search.open => self.close_search(window, cx),
            "escape" if self.selected.is_some() => {
                self.selected = None;
                self.anchor = None;
                cx.notify();
            }
            "end" => self.jump_to_end(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // ---- pieces of the view ----

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let (status, colour): (SharedString, u32) = match &self.run {
            Run::Idle => ("Not running".into(), MUTED),
            Run::Starting => ("Starting…".into(), MUTED),
            Run::Running => ("Running".into(), SUCCESS),
            Run::Exited(exit) if exit.success => (
                format!("Exited normally ({})", exit.description).into(),
                MUTED,
            ),
            Run::Exited(exit) => (format!("Crashed ({})", exit.description).into(), DANGER),
        };
        let can_play = matches!(self.run, Run::Idle | Run::Exited(_));
        let total = self.buffer.len();
        let mut counts = if self.filtering() {
            format!("{} of {total} lines", self.rows.len())
        } else {
            format!("{total} lines")
        };
        if self.trimmed > 0 {
            counts.push_str(&format!(" · {} older kept in the log file", self.trimmed));
        }
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .font_family(DISPLAY_FONT_FAMILY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(22.))
                            .text_color(rgb(TEXT))
                            .child("Game log"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(13.))
                            .text_color(rgb(colour))
                            .when(matches!(self.run, Run::Running), |d| {
                                d.child(div().size(px(7.)).rounded_full().bg(rgb(SUCCESS)))
                            })
                            .child(status),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(FAINT))
                            .child(counts),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .when(can_play, |d| {
                        d.child(
                            button("log-play", "Play", true)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(LogViewEvent::Play))),
                        )
                    })
                    .child(
                        button("log-close", "Close", false)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(LogViewEvent::Close))),
                    ),
            )
    }

    fn search_field(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let focused = self.search_focus.is_focused(window);
        let query = &self.search.query;
        let text = if query.is_empty() {
            div()
                .text_color(rgb(FAINT))
                .child("Find in log")
                .into_any_element()
        } else {
            div()
                .whitespace_nowrap()
                .overflow_hidden()
                .child(query.clone())
                .into_any_element()
        };
        let caret = || div().flex_none().w(px(1.5)).h(px(15.)).bg(rgb(TEXT));
        let (before, after) = match (focused, query.is_empty()) {
            (true, true) => (Some(caret()), None),
            (true, false) => (None, Some(caret())),
            (false, _) => (None, None),
        };
        let summary = self.search.summary();
        let none = summary.as_deref() == Some("No matches");
        let has_matches = !self.search.matches().is_empty();
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("log-search")
                    .track_focus(&self.search_focus)
                    .w(px(190.))
                    .h(px(28.))
                    .px_2p5()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(RADIUS))
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(if focused { solid(ACCENT) } else { border() })
                    .cursor_text()
                    .text_size(px(13.))
                    .text_color(rgb(TEXT))
                    .on_key_down(cx.listener(Self::search_key))
                    .on_click(cx.listener(|this, _, window, cx| {
                        window.focus(&this.search_focus, cx);
                        cx.notify();
                    }))
                    .children(before)
                    .child(text)
                    .children(after)
                    .child(div().flex_1())
                    .children(summary.map(|s| {
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(rgb(if none { ERROR_TEXT } else { MUTED }))
                            .child(s)
                    })),
            )
            .child(
                icon_button("search-prev", "↑", has_matches)
                    .on_click(cx.listener(|this, _, _, cx| this.step_search(false, cx))),
            )
            .child(
                icon_button("search-next", "↓", has_matches)
                    .on_click(cx.listener(|this, _, _, cx| this.step_search(true, cx))),
            )
            .child(
                icon_button("search-close", "✕", true)
                    .on_click(cx.listener(|this, _, window, cx| this.close_search(window, cx))),
            )
    }

    fn toolbar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let mut chips = div().flex().gap_0p5();
        for (level, label) in FILTERS {
            let i = level_index(level);
            let count = self.counts[i];
            chips = chips.child(
                chip(
                    SharedString::from(format!("level-{label}")),
                    label,
                    (count > 0).then_some(count),
                    self.levels[i],
                    level_colour(level),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.levels[i] = !this.levels[i];
                    this.rebuild(cx);
                })),
            );
        }
        let copy = match (self.copied, self.selected, self.filtering()) {
            (true, ..) => "Copied",
            (_, Some(_), _) => "Copy selected",
            (_, None, true) => "Copy shown",
            _ => "Copy all",
        };
        let left = if self.search.open {
            self.search_field(window, cx)
        } else {
            div().child(
                ghost("open-search", "Search")
                    .child(div().text_color(rgb(FAINT)).child("Ctrl+F"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_search(window, cx))),
            )
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(div().flex().items_center().gap_3().child(left).child(chips))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        switch("autoscroll", "Autoscroll", self.following()).on_click(cx.listener(
                            |this, _, _, cx| {
                                let on = this.following();
                                this.set_autoscroll(!on, cx)
                            },
                        )),
                    )
                    .child(switch("wrap", "Wrap", self.wrap).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.wrap = !this.wrap;
                            this.list.remeasure();
                            cx.notify();
                        },
                    )))
                    .child(switch("times", "Time", self.times).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.times = !this.times;
                            this.list.remeasure();
                            cx.notify();
                        },
                    )))
                    .child(div().w(px(1.)).h(px(16.)).mx_1().bg(rgb(SEPARATOR)))
                    .child(
                        ghost("log-copy", copy)
                            .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                    )
                    .child(
                        ghost("log-clear", "Clear")
                            .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                    )
                    .child(ghost("log-open-file", "Open file").on_click(|_, _, _| {
                        let _ = open::that(game::log_path());
                    })),
            )
    }

    fn render_row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(ix).cloned() else {
            return div().h(px(LINE_HEIGHT)).into_any_element();
        };
        let Some(line) = self.buffer.get(row.seq) else {
            return div().h(px(LINE_HEIGHT)).into_any_element();
        };
        let level = line.effective;
        let note = line.source == Source::Launcher && level != Level::Error;
        let colour = if note {
            ACCENT_HOVER
        } else if row.child && level == Level::Info {
            MUTED
        } else {
            level_colour(level)
        };
        let seq = row.seq;
        let selected = self.selected.is_some_and(|(a, b)| seq >= a && seq <= b);
        let current = self.search.current_seq() == Some(seq);

        // Where the message starts: after the target, and any indentation.
        let text = line.text.as_str();
        let mut start = line.target.as_ref().map_or(line.body, |t| t.end);
        start += text[start..].len() - text[start..].trim_start().len();
        let target = (!row.child)
            .then(|| line.target.clone())
            .flatten()
            .map(|t| short_target(&text[t]));
        let message = &text[start..];

        let mut highlights = Vec::new();
        for m in log_line::find_all(message, &self.search.query) {
            if !m.is_empty() {
                highlights.push((
                    m,
                    HighlightStyle {
                        color: Some(rgb(BACKGROUND).into()),
                        background_color: Some(
                            rgb(if current { ACCENT_HOVER } else { WARNING }).into(),
                        ),
                        ..Default::default()
                    },
                ));
            }
        }
        // Minecraft `§` colours and styles (chat lines), under the search
        // highlights.
        let mc = line.mc.iter().filter_map(|run| {
            if run.range.end <= start {
                return None;
            }
            let range = run.range.start.max(start) - start..run.range.end - start;
            if range.is_empty() {
                return None;
            }
            let st = run.style;
            Some((
                range,
                HighlightStyle {
                    color: st.rgb.map(|c| rgb(c).into()),
                    font_weight: st.bold.then_some(FontWeight::BOLD),
                    font_style: st.italic.then_some(gpui::FontStyle::Italic),
                    underline: st.underline.then(|| gpui::UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    strikethrough: st.strikethrough.then(|| gpui::StrikethroughStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ))
        });
        let highlights: Vec<_> =
            gpui::combine_highlights(mc.collect::<Vec<_>>(), highlights).collect();
        let message =
            StyledText::new(SharedString::from(message.to_string())).with_highlights(highlights);

        let tint = match level {
            Level::Error => Some((ERROR_TEXT, 0x1c)),
            Level::Warn => Some((WARNING, 0x14)),
            _ => None,
        };
        let time = self
            .times
            .then(|| line.short_time().map(str::to_string))
            .flatten();
        let level_label = line.level.map(|l| (short_level(l), label_colour(l)));
        let has_time_column = self.times && !row.child;
        let folded = row.folded;
        let caret = row.is_group().then_some(if folded { "▸" } else { "▾" });
        let hidden = row.children;
        let group = row.is_group();
        let count = row.count;

        let mut el = div()
            .id(ElementId::from(("log-row", ix)))
            .relative()
            .flex()
            .w_full()
            .min_h(px(LINE_HEIGHT))
            .pl(px(ROW_PADDING))
            .pr(px(ROW_PADDING))
            .font_family(MONO_FONT_FAMILY)
            .text_size(px(FONT_SIZE))
            .line_height(px(LINE_HEIGHT))
            .when(!self.wrap, |d| d.whitespace_nowrap())
            .when(note, |d| d.mt_1())
            .hover(|d| d.bg(alpha(0xffffff, 0x08)))
            .when_some(tint, |d, (c, a)| d.bg(alpha(c, a)))
            .when(selected, |d| d.bg(alpha(ACCENT, 0x38)))
            .when(current && !selected, |d| d.bg(alpha(ACCENT, 0x22)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.click_row(seq, event.modifiers().shift, cx);
            }));
        // The bar down the left edge of a warning or error.
        if let Some((c, _)) = tint {
            el = el.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(3.))
                    .bg(rgb(c)),
            );
        }
        el = el.child(
            div()
                .flex_none()
                .w(px(CARET_WIDTH))
                .text_color(rgb(FAINT))
                .children(caret.map(|c| {
                    div()
                        .id(ElementId::from(("log-caret", ix)))
                        .cursor_pointer()
                        .hover(|d| d.text_color(rgb(TEXT)))
                        .child(c)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_group(seq, cx);
                        }))
                })),
        );
        if row.child {
            el = el.child(div().flex_none().w(px(CHILD_INDENT)));
            let indent = if self.times { TIME_WIDTH } else { 0. } + LEVEL_WIDTH;
            el = el.child(div().flex_none().w(px(indent)));
        } else {
            if has_time_column {
                el = el.child(
                    div()
                        .flex_none()
                        .w(px(TIME_WIDTH))
                        .text_color(rgb(TIME))
                        .children(time),
                );
            }
            el = el.child(
                div()
                    .flex_none()
                    .w(px(LEVEL_WIDTH))
                    .children(level_label.map(|(label, c)| div().text_color(rgb(c)).child(label))),
            );
        }
        if let Some(target) = target {
            el = el.child(
                div()
                    .flex_none()
                    .mr(px(CHAR_WIDTH * 1.5))
                    .text_color(rgb(HEADER))
                    .child(target),
            );
        }
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(rgb(colour))
                .child(message),
        );
        if count > 1 {
            el = el.child(badge(format!("×{count}"), ACCENT_HOVER));
        }
        if group && folded {
            el = el.child(
                badge(format!("+{hidden} lines"), MUTED)
                    .id(ElementId::from(("log-more", ix)))
                    .cursor_pointer()
                    .hover(|d| d.bg(hover_wash()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_group(seq, cx);
                    })),
            );
        }
        el.into_any_element()
    }

    fn lines(&self, cx: &mut Context<Self>) -> Div {
        let lines = list(
            self.list.clone(),
            cx.processor(|this, ix, _, cx| this.render_row(ix, cx)),
        )
        .py_1p5();
        let scroller = if self.wrap {
            div().size_full().child(lines.size_full())
        } else {
            let width = CARET_WIDTH
                + TIME_WIDTH
                + LEVEL_WIDTH
                + CHILD_INDENT
                + ROW_PADDING * 2.
                + CHAR_WIDTH * self.widest as f32;
            // In steps, so the lines aren't measured again for every char.
            let width = (width / 400.).ceil() * 400.;
            div().size_full().child(
                div()
                    .id("log-sideways")
                    .size_full()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .child(lines.h_full().min_w_full().w(px(width))),
            )
        };
        let empty = self.rows.is_empty().then(|| {
            let text = if !self.buffer.is_empty() {
                "No lines at these levels."
            } else if matches!(self.run, Run::Starting | Run::Running) {
                "Waiting for the game's output…"
            } else {
                "Nothing logged."
            };
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(14.))
                .text_color(rgb(FAINT))
                .child(text)
        });
        let pill = (!self.following() && self.unseen > 0).then(|| {
            let label = match self.unseen {
                1 => "↓ 1 new line".to_string(),
                n => format!("↓ {n} new lines"),
            };
            div().absolute().bottom_3().right_5().child(
                div()
                    .id("jump-to-end")
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(rgb(ACCENT))
                    .shadow_md()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(ACCENT_HOVER)))
                    .text_size(px(13.))
                    .text_color(rgb(TEXT))
                    .child(label)
                    .on_click(cx.listener(|this, _, _, cx| this.jump_to_end(cx))),
            )
        });
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .rounded(px(RADIUS))
            .overflow_hidden()
            .bg(rgb(BACKGROUND))
            .border_1()
            .border_color(border())
            .child(scroller)
            .children(empty)
            .children(pill)
    }
}

impl Render for LogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        if self.following() {
            self.unseen = 0;
        }
        let crashed = matches!(&self.run, Run::Exited(exit) if !exit.success);
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2p5()
            .track_focus(&self.focus)
            .key_context("LogView")
            .on_key_down(cx.listener(Self::key))
            // A click outside the search field leaves it.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.search_focus.is_focused(window) {
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }
                }),
            )
            .child(self.header(cx))
            .when(crashed, |d| {
                d.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .rounded(px(RADIUS))
                        .bg(alpha(DANGER_BACKGROUND, 0xe0))
                        .text_size(px(13.))
                        .text_color(rgb(ERROR_TEXT))
                        .child("The game crashed. The last lines of its log usually say why."),
                )
            })
            .child(self.toolbar(window, cx))
            .child(self.lines(cx))
    }
}

/// A small text button; `primary` fills it with the accent.
fn button(id: &'static str, label: &str, primary: bool) -> Stateful<Div> {
    let (bg, hover) = if primary {
        (ACCENT, ACCENT_HOVER)
    } else {
        (BUTTON, BUTTON_HOVER)
    };
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded(px(RADIUS))
        .bg(rgb(bg))
        .cursor_pointer()
        .hover(move |d| d.bg(rgb(hover)))
        .text_size(px(13.))
        .text_color(rgb(TEXT))
        .child(label.to_string())
}

/// A toolbar button with no fill until hovered.
fn ghost(id: &'static str, label: &str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .px_2p5()
        .h(px(28.))
        .rounded(px(RADIUS))
        .cursor_pointer()
        .hover(|d| d.bg(hover_wash()))
        .text_size(px(13.))
        .text_color(rgb(MUTED))
        .child(label.to_string())
}

fn icon_button(id: &'static str, glyph: &str, enabled: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(px(RADIUS))
        .text_size(px(14.))
        .text_color(rgb(if enabled { MUTED } else { SEPARATOR }))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|d| d.bg(hover_wash()).text_color(rgb(TEXT)))
        })
        .child(glyph.to_string())
}

/// A level chip: a dot in the level's colour, its name and how many lines.
fn chip(id: SharedString, label: &str, count: Option<u64>, on: bool, colour: u32) -> Stateful<Div> {
    div()
        .id(ElementId::Name(id))
        .flex()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .h(px(28.))
        .rounded(px(RADIUS))
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(rgb(if on { TEXT } else { FAINT }))
        .when(on, |d| d.bg(alpha(colour, 0x22)))
        .hover(|d| d.bg(hover_wash()))
        .child(
            div()
                .size(px(7.))
                .rounded_full()
                .bg(if on { rgb(colour) } else { rgb(SEPARATOR) }),
        )
        .child(label.to_string())
        .children(count.map(|n| {
            div()
                .text_color(rgb(if on { MUTED } else { SEPARATOR }))
                .child(compact(n))
        }))
}

/// 1234 as `1.2k`.
fn compact(n: u64) -> String {
    match n {
        0..=9_999 => n.to_string(),
        10_000..=999_999 => format!("{}k", n / 1000),
        _ => format!("{}M", n / 1_000_000),
    }
}

/// An on/off toggle: the label, lit when on.
fn switch(id: &'static str, label: &str, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .px_2p5()
        .h(px(28.))
        .flex()
        .items_center()
        .rounded(px(RADIUS))
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(rgb(if on { TEXT } else { FAINT }))
        .when(on, |d| d.bg(alpha(ACCENT, 0x40)))
        .hover(|d| d.bg(hover_wash()))
        .child(label.to_string())
}

/// A small tag after a line's text.
fn badge(text: String, colour: u32) -> Div {
    div()
        .flex_none()
        .self_start()
        .ml_2()
        .mt(px(2.))
        .px_1p5()
        .h(px(16.))
        .flex()
        .items_center()
        .rounded_full()
        .bg(alpha(colour, 0x22))
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(rgb(colour))
        .child(text)
}

#[cfg(test)]
mod tests {
    use gpui::{Entity, ScrollDelta, ScrollEvent, TestAppContext, point};

    use super::*;

    fn lines() -> Vec<String> {
        [
            "\x1b[2m2026-12-13T18:09:52.502825Z\x1b[0m \x1b[32m INFO\x1b[0m \x1b[2mpomme_client\x1b[0m\x1b[2m:\x1b[0m Installation directory: /x",
            "2026-12-13T18:09:52.505983Z  WARN gilrs::gamepad: No mapping found",
            "\tDefault mapping will be used.",
            "2026-12-13T18:09:53Z DEBUG wgpu: adapter",
            "2026-12-13T18:09:54Z ERROR pomme_client::net: lost connection",
        ]
        .map(String::from)
        .to_vec()
    }

    /// The text of each row shown.
    fn shown(view: &Entity<LogView>, cx: &mut gpui::VisualTestContext) -> Vec<String> {
        view.read_with(cx, |log, _| {
            assert_eq!(log.list.item_count(), log.rows.len());
            log.rows
                .iter()
                .map(|r| log.buffer.get(r.seq).unwrap().text.clone())
                .collect()
        })
    }

    #[gpui::test]
    fn filters_by_level(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| LogView::new(cx));
        view.update(cx, |log, cx| {
            log.start(cx);
            log.running(cx);
            log.append(lines(), cx);
        });
        cx.run_until_parked();
        // The continuation is a row of its own, under the warning.
        assert_eq!(shown(&view, cx).len(), 5);
        assert_eq!(view.read_with(cx, |log, _| log.counts), [1, 1, 1, 1]);

        // Warn off: the warning goes, and the line under it.
        view.update(cx, |log, cx| {
            log.levels[1] = false;
            log.rebuild(cx);
        });
        let lines = shown(&view, cx);
        assert_eq!(lines.len(), 3);
        assert!(!lines.iter().any(|l| l.contains("mapping")));

        // The exit note shows through any filter; new lines are filtered as
        // they come.
        view.update(cx, |log, cx| {
            log.append(vec!["2026-12-13T18:09:55Z  WARN a: hidden".into()], cx);
            log.append(vec!["2026-12-13T18:09:55Z  INFO a: unrelated".into()], cx);
            log.finish(
                Exit {
                    success: false,
                    description: "exit status: 1".into(),
                },
                cx,
            );
        });
        let lines = shown(&view, cx);
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[4], "The game crashed (exit status: 1).");
        cx.run_until_parked();

        // Drawn without wrapping or times too.
        view.update(cx, |log, cx| {
            log.wrap = false;
            log.times = false;
            log.levels[1] = true;
            log.rebuild(cx);
        });
        cx.run_until_parked();
        assert_eq!(shown(&view, cx).len(), 8);
    }

    #[gpui::test]
    fn searching_counts_and_steps(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| LogView::new(cx));
        view.update(cx, |log, cx| log.append(lines(), cx));
        cx.run_until_parked();
        view.update_in(cx, |log, window, cx| log.open_search(window, cx));
        cx.simulate_keystrokes("l o s t");
        assert_eq!(
            view.read_with(cx, |log, _| log.search.query.clone()),
            "lost"
        );
        assert_eq!(
            view.read_with(cx, |log, _| log.search.summary()).as_deref(),
            Some("1 of 1")
        );
        // Searching doesn't filter.
        assert_eq!(shown(&view, cx).len(), 5);
        cx.simulate_keystrokes("backspace backspace backspace backspace m a p");
        assert_eq!(
            view.read_with(cx, |log, _| log.search.summary()).as_deref(),
            Some("1 of 2")
        );
        cx.simulate_keystrokes("enter");
        assert_eq!(
            view.read_with(cx, |log, _| log.search.summary()).as_deref(),
            Some("2 of 2")
        );
        cx.simulate_keystrokes("shift-enter");
        assert_eq!(
            view.read_with(cx, |log, _| log.search.summary()).as_deref(),
            Some("1 of 2")
        );
        cx.simulate_keystrokes("x");
        assert_eq!(
            view.read_with(cx, |log, _| log.search.summary()).as_deref(),
            Some("No matches")
        );
        cx.simulate_keystrokes("escape");
        assert!(!view.read_with(cx, |log, _| log.search.open));
        assert_eq!(view.read_with(cx, |log, _| log.search.query.clone()), "");
    }

    #[gpui::test]
    fn ctrl_f_opens_the_search(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| LogView::new(cx));
        view.update(cx, |log, cx| log.append(lines(), cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-f");
        assert!(view.read_with(cx, |log, _| log.search.open));
        cx.simulate_keystrokes("w g");
        assert_eq!(view.read_with(cx, |log, _| log.search.query.clone()), "wg");
        cx.simulate_keystrokes("escape");
        assert!(!view.read_with(cx, |log, _| log.search.open));
    }

    #[gpui::test]
    fn copies_the_selection(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| LogView::new(cx));
        view.update(cx, |log, cx| log.append(lines(), cx));
        cx.run_until_parked();
        view.update(cx, |log, cx| {
            log.click_row(3, false, cx);
            log.click_row(4, true, cx);
        });
        cx.simulate_keystrokes("ctrl-c");
        let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
        assert_eq!(
            copied,
            "2026-12-13T18:09:53Z DEBUG wgpu: adapter\n\
             2026-12-13T18:09:54Z ERROR pomme_client::net: lost connection\n"
        );
        cx.simulate_keystrokes("escape");
        assert_eq!(view.read_with(cx, |log, _| log.selected), None);
    }

    #[gpui::test]
    fn follows_the_end_until_scrolled_up(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| LogView::new(cx));
        let batch = |from: usize| {
            (from..from + 300)
                .map(|i| format!("2026-12-13T18:09:53Z  INFO a: line {i}"))
                .collect()
        };
        view.update(cx, |log, cx| log.append(batch(0), cx));
        cx.run_until_parked();
        assert!(view.read_with(cx, |log, _| log.following()));

        cx.simulate_event(ScrollEvent {
            position: point(px(300.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(400.))),
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(!view.read_with(cx, |log, _| log.following()));
        // New lines don't pull it back down, and are counted for the pill.
        let top = view.read_with(cx, |log, _| log.list.logical_scroll_top().item_ix);
        view.update(cx, |log, cx| log.append(batch(300), cx));
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |log, _| log.list.logical_scroll_top().item_ix),
            top
        );
        assert_eq!(view.read_with(cx, |log, _| log.unseen), 300);

        view.update(cx, |log, cx| log.jump_to_end(cx));
        cx.run_until_parked();
        view.update(cx, |log, cx| log.append(batch(600), cx));
        cx.run_until_parked();
        assert!(view.read_with(cx, |log, _| log.following()));
        assert!(view.read_with(cx, |log, _| log.list.logical_scroll_top().item_ix) > 800);
    }

    #[gpui::test]
    fn keeps_at_most_the_cap(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| LogView::with_cap(3, cx));
        view.update(cx, |log, cx| {
            log.append(lines(), cx);
            log.append(vec!["2026-12-13T18:09:55Z  INFO a: one more".into()], cx);
        });
        cx.run_until_parked();
        let lines = shown(&view, cx);
        assert_eq!(lines.len(), 3);
        assert!(lines[2].ends_with("one more"));
        assert_eq!(view.read_with(cx, |log, _| log.trimmed), 3);

        view.update(cx, |log, cx| log.clear(cx));
        assert!(shown(&view, cx).is_empty());
        assert_eq!(view.read_with(cx, |log, _| log.trimmed), 0);
    }

    #[gpui::test]
    fn a_hundred_thousand_lines_stay_cheap(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| LogView::new(cx));
        let started = std::time::Instant::now();
        view.update(cx, |log, cx| {
            for chunk in 0..100 {
                let batch = (0..2000)
                    .map(|i| {
                        format!(
                            "2026-12-13T18:09:53Z  INFO a::b: line {}",
                            (chunk * 2000 + i) / 3
                        )
                    })
                    .collect();
                log.append(batch, cx);
            }
        });
        cx.run_until_parked();
        // Capped, and folded (every third line is the same as the one before).
        assert_eq!(
            view.read_with(cx, |log, _| log.buffer.len()),
            log_line::MAX_LINES
        );
        assert!(view.read_with(cx, |log, _| log.rows.len()) < log_line::MAX_LINES / 2);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
