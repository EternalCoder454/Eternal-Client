//! Eternal: the book screens. `BookView` is vanilla `BookViewScreen` (a
//! written book in hand, or the book on a lectern as `LecternScreen`), and
//! `BookEdit` is `BookEditScreen` with its `BookSignScreen`.

use std::time::Instant;

use pomme_item::ItemStack;
use pomme_item::components::{WritableBookContent, WrittenBookContent};

use crate::app::input::KeyBindings;
use crate::chat_component::{ClickEvent, Component, ComponentText};
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::ui::book_extras::{self, Found, History, Snapshot};
use crate::ui::chat::{StyleHitRegion, push_hit_regions, push_hover_tooltip, style_at, wrap_spans};
use crate::ui::common::{self, FIELD_SELECTION, FONT_SIZE, hit_test, push_button};
use crate::ui::text::{TextSpan, format_component_spans};
use crate::ui::text_edit::{MultilineField, SystemClipboard, TextInputEvent, caret_visible};

/// `BookViewScreen.IMAGE_WIDTH` and `IMAGE_HEIGHT`.
const IMAGE: f32 = 192.0;
/// `BookViewScreen.TEXT_WIDTH`.
const TEXT_WIDTH: f32 = 114.0;
/// `BookViewScreen.TEXT_HEIGHT`, which holds 14 lines.
const VIEW_LINES: usize = 128 / 9;
/// `BookEditScreen.TEXT_HEIGHT`, which holds 14 lines too.
const EDIT_LINES: usize = 126 / 9;
/// `WritableBookContent.PAGE_EDIT_LENGTH`.
const PAGE_LENGTH: usize = 1024;
/// `WritableBookContent.MAX_PAGES`.
const MAX_PAGES: usize = 100;
/// The title box's `setMaxLength`.
const TITLE_BOX_LENGTH: usize = 15;
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// `ChatFormatting.DARK_GRAY`.
const DARK_GRAY: [f32; 4] = common::rgb(0x555555);

/// The pages a stack's book components hold, as `BookAccess.fromItem` reads
/// them; `None` when it holds neither.
pub fn pages_of(stack: &ItemStack) -> Option<Vec<Component>> {
    let stack = stack.as_present()?;
    if let Some(book) = stack.component::<WrittenBookContent>() {
        return Some(
            book.pages
                .iter()
                .map(|page| {
                    page.get(false)
                        .component()
                        .unwrap_or_else(|| Component::text(""))
                })
                .collect(),
        );
    }
    let book = stack.component::<WritableBookContent>()?;
    Some(
        book.page_texts(false)
            .into_iter()
            .map(Component::text)
            .collect(),
    )
}

/// What a frame of a book screen asks of the app.
#[derive(Debug, Default, PartialEq)]
pub struct BookOutput {
    /// Done, or Escape: close the screen.
    pub close: bool,
    /// A page button on a lectern: `LecternMenu`'s button id.
    pub lectern_button: Option<i32>,
    /// A `run_command` click event.
    pub command: Option<String>,
    /// An `open_url` click event.
    pub url: Option<String>,
    /// The page changed locally, which turns with a sound.
    pub turned: bool,
}

/// `BookViewScreen`.
pub struct BookView {
    pages: Vec<Component>,
    pub page: usize,
    lectern: bool,
    /// The page the wrapped lines are for.
    cached: Option<usize>,
    lines: Vec<Vec<TextSpan>>,
    regions: Vec<StyleHitRegion>,
    /// Eternal: Ctrl+F's search text, while the box is open.
    search: Option<String>,
    /// Eternal: what the last search found.
    search_note: Option<String>,
    /// Eternal: what keys asked for since the last frame.
    pending: BookOutput,
    started: Instant,
}

impl BookView {
    pub fn new(pages: Vec<Component>, lectern: bool) -> Self {
        Self {
            pages,
            page: 0,
            lectern,
            cached: None,
            lines: Vec::new(),
            regions: Vec::new(),
            search: None,
            search_note: None,
            pending: BookOutput::default(),
            started: Instant::now(),
        }
    }

    /// Eternal: the search box has the keyboard.
    pub fn searching(&self) -> bool {
        self.search.is_some()
    }

    /// Eternal: Ctrl+F opens the search box, or closes it.
    pub fn toggle_search(&mut self) {
        self.search = if self.search.is_some() {
            None
        } else {
            Some(String::new())
        };
        self.search_note = None;
    }

    /// Eternal: Home and End go to the first and last page.
    pub fn jump(&mut self, first: bool) {
        let page = if first {
            1
        } else {
            self.pages.len().max(1) as i32
        };
        let mut out = std::mem::take(&mut self.pending);
        self.click(&ClickEvent::ChangePage(page), &mut out);
        self.pending = out;
    }

    /// Eternal: typing into the search box. Enter looks for the text on the
    /// pages after this one, or goes to a page number.
    pub fn handle_search_input(&mut self, events: &[TextInputEvent]) {
        use winit::keyboard::KeyCode;
        for event in events {
            let Some(query) = self.search.as_mut() else {
                return;
            };
            match event {
                TextInputEvent::Char(c) if *c >= ' ' && *c != '\u{7f}' => query.push(*c),
                TextInputEvent::Key {
                    code: KeyCode::Backspace,
                    ..
                } => {
                    query.pop();
                }
                TextInputEvent::Key {
                    code: KeyCode::Enter | KeyCode::NumpadEnter,
                    ..
                } => {
                    let query = query.clone();
                    let texts: Vec<String> =
                        self.pages.iter().map(|page| page.plain_text()).collect();
                    let target = match book_extras::search(&texts, &query, self.page) {
                        Found::Page(page) => {
                            self.search_note = None;
                            Some(page)
                        }
                        Found::Text { page, pages_with } => {
                            self.search_note = Some(format!("{pages_with} page(s) match"));
                            Some(page)
                        }
                        Found::None => {
                            self.search_note = Some("Not found".to_owned());
                            None
                        }
                    };
                    if let Some(page) = target {
                        let mut out = std::mem::take(&mut self.pending);
                        self.click(&ClickEvent::ChangePage(page as i32 + 1), &mut out);
                        self.pending = out;
                    }
                }
                _ => {}
            }
        }
    }

    /// The page counter's text, for the harness.
    #[cfg(feature = "test-harness")]
    pub fn counter(&self) -> String {
        format!("Page {} of {}", self.page + 1, self.pages.len().max(1))
    }

    /// `setBookAccess`: the book changed, from the lectern's slot.
    pub fn set_pages(&mut self, pages: Vec<Component>) {
        self.pages = pages;
        self.cached = None;
        self.page = self.page.min(self.pages.len().saturating_sub(1));
    }

    /// `getPageInRange` and `setPage`.
    pub fn set_page(&mut self, page: i32) -> bool {
        let last = self.pages.len().max(1) as i32 - 1;
        let page = page.clamp(0, last) as usize;
        let changed = page != self.page;
        self.page = page;
        changed
    }

    /// The left edge of the 192 wide page, in gui units (`backgroundLeft`).
    fn left(screen_w: f32, gs: f32) -> f32 {
        ((common::gui_size(screen_w, gs) - IMAGE) / 2.0).floor()
    }

    /// `pageBack` and `pageForward` on a held book; a lectern asks the
    /// server instead.
    fn turn(&mut self, forward: bool, out: &mut BookOutput) {
        if self.lectern {
            out.lectern_button = Some(if forward { 2 } else { 1 });
        } else if forward && self.page + 1 < self.pages.len() {
            self.page += 1;
            out.turned = true;
        } else if !forward && self.page > 0 {
            self.page -= 1;
            out.turned = true;
        }
    }

    /// `handleClickEvent`.
    fn click(&mut self, event: &ClickEvent, out: &mut BookOutput) {
        match event {
            ClickEvent::ChangePage(page) => {
                // `forcePage`: a lectern asks the server for 100 + page.
                let page = page - 1;
                if self.lectern {
                    if page >= 0 && (page as usize) < self.pages.len() {
                        out.lectern_button = Some(100 + page);
                    }
                } else if self.set_page(page) {
                    out.turned = true;
                }
            }
            ClickEvent::RunCommand(command) => {
                out.command = Some(command.clone());
                // `closeContainerOnServer`: a lectern's menu closes.
                out.close = self.lectern;
            }
            ClickEvent::OpenUrl(url) => out.url = Some(url.clone()),
            ClickEvent::CopyToClipboard(value) => {
                common::set_clipboard(value);
            }
            // `defaultHandleGameClickEvent` leaves the rest to the chat
            // screen's own handling, which a book has no input line for.
            _ => {}
        }
    }

    /// Draws the page and takes this frame's input. `may_build` shows a
    /// lectern's Take Book. `lectern_page` is the page the lectern menu is
    /// at.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        elements: &mut Vec<MenuElement>,
        screen_w: f32,
        screen_h: f32,
        gs: f32,
        cursor: (f32, f32),
        clicked: bool,
        key_turn: i32,
        lectern_page: Option<i32>,
        may_build: bool,
        advanced_tooltips: bool,
        bindings: &KeyBindings,
        width0: &dyn Fn(&[TextSpan]) -> f32,
    ) -> BookOutput {
        let mut out = std::mem::take(&mut self.pending);
        if let Some(page) = lectern_page {
            self.set_page(page);
        }
        // `Screen.extractBackground` over a world: blurred, then dimmed.
        elements.push(MenuElement::BlurBackground);
        common::push_menu_background(elements, screen_w, screen_h);
        let left = Self::left(screen_w, gs);
        let top = 2.0;
        let to_px = |x: f32, y: f32| ((left + x) * gs, (top + y) * gs);
        let (bx, by) = to_px(0.0, 0.0);
        elements.push(MenuElement::Image {
            x: bx,
            y: by,
            w: IMAGE * gs,
            h: IMAGE * gs,
            sprite: SpriteId::BookBackground,
            tint: common::WHITE,
        });

        // Wrapped to 114 under `PAGE_TEXT_STYLE`: black, no shadow.
        if self.cached != Some(self.page) {
            self.cached = Some(self.page);
            self.lines = match self.pages.get(self.page) {
                Some(page) => wrap_spans(&format_component_spans(page, BLACK), TEXT_WIDTH, width0),
                None => Vec::new(),
            };
        }
        let fs = FONT_SIZE * gs;
        let page_count = self.pages.len().max(1);
        let indicator = crate::lang::translate("book.pageIndicator")
            .unwrap_or("Page %1$s of %2$s")
            .replace("%1$s", &(self.page + 1).to_string())
            .replace("%2$s", &page_count.to_string());
        let indicator = vec![TextSpan::new(indicator, BLACK)];
        // `TextAlignment.RIGHT` at x 148.
        let (ix, iy) = to_px(148.0 - width0(&indicator), 16.0);
        elements.push(MenuElement::McText {
            x: ix,
            y: iy,
            spans: indicator,
            scale: fs,
            centered: false,
            shadow: false,
        });
        self.regions.clear();
        for (row, line) in self.lines.iter().take(VIEW_LINES).enumerate() {
            let (x, y) = to_px(36.0, 30.0 + row as f32 * 9.0);
            push_hit_regions(&mut self.regions, line, x, y, 9.0 * gs, &|span| {
                width0(std::slice::from_ref(span)) * gs
            });
            elements.push(MenuElement::McText {
                x,
                y,
                spans: line.clone(),
                scale: fs,
                centered: false,
                shadow: false,
            });
        }

        // The turn buttons, 23x13 at the page's bottom corners.
        let shown_page = self.page;
        let forward_visible = shown_page + 1 < page_count;
        let back_visible = shown_page > 0;
        for (visible, x, forward) in [(back_visible, 43.0, false), (forward_visible, 116.0, true)] {
            if !visible {
                continue;
            }
            let (px, py) = to_px(x, 157.0);
            let rect = [px, py, 23.0 * gs, 13.0 * gs];
            let hovered = hit_test(cursor, rect);
            let sprite = match (forward, hovered) {
                (true, false) => SpriteId::BookPageForward,
                (true, true) => SpriteId::BookPageForwardHighlighted,
                (false, false) => SpriteId::BookPageBackward,
                (false, true) => SpriteId::BookPageBackwardHighlighted,
            };
            elements.push(MenuElement::Image {
                x: px,
                y: py,
                w: rect[2],
                h: rect[3],
                sprite,
                tint: common::WHITE,
            });
            if clicked && hovered {
                self.turn(forward, &mut out);
            }
        }
        match key_turn {
            1 if forward_visible => self.turn(true, &mut out),
            -1 if back_visible => self.turn(false, &mut out),
            _ => {}
        }

        // The menu buttons under the page: Done, and a lectern's Take Book.
        let gui_w = common::gui_size(screen_w, gs);
        let menu_top = (top + IMAGE + 2.0) * gs;
        let done = crate::lang::translate("gui.done").unwrap_or("Done");
        let take = crate::lang::translate("lectern.take_book").unwrap_or("Take Book");
        let mut buttons = vec![];
        if self.lectern && may_build {
            let half = (gui_w / 2.0).floor();
            buttons.push((done, (half - 100.0) * gs, 98.0 * gs, 0));
            buttons.push((take, (half + 2.0) * gs, 98.0 * gs, 3));
        } else {
            buttons.push((done, ((gui_w - 200.0) / 2.0).floor() * gs, 200.0 * gs, 0));
        }
        for (label, x, w, id) in buttons {
            let hovered = push_button(
                elements,
                cursor,
                x,
                menu_top,
                w,
                20.0 * gs,
                gs,
                fs,
                label,
                true,
            );
            if clicked && hovered {
                if id == 0 {
                    out.close = true;
                } else {
                    out.lectern_button = Some(id);
                }
            }
        }

        // Eternal: the search box, or the keys that open it.
        {
            let y = menu_top + 22.0 * gs;
            let x = ((gui_w - 200.0) / 2.0).floor() * gs;
            let (label, color) = match &self.search {
                Some(query) => {
                    let caret = if crate::ui::text_edit::caret_visible(self.started) {
                        "_"
                    } else {
                        ""
                    };
                    elements.push(MenuElement::Rect {
                        x,
                        y,
                        w: 200.0 * gs,
                        h: 12.0 * gs,
                        corner_radius: 0.0,
                        color: [0.0, 0.0, 0.0, 0.7],
                    });
                    (format!("Search or page no.: {query}{caret}"), common::WHITE)
                }
                None => (
                    "Ctrl+F search  Home/End first/last".to_owned(),
                    [0.75, 0.75, 0.75, 1.0],
                ),
            };
            elements.push(MenuElement::McText {
                x: x + 2.0 * gs,
                y: y + 2.0 * gs,
                spans: vec![TextSpan::new(label, color)],
                scale: fs,
                centered: false,
                shadow: true,
            });
            if let Some(note) = &self.search_note {
                let w = width0(&[TextSpan::new(note.clone(), color)]);
                elements.push(MenuElement::McText {
                    x: x + 2.0 * gs + 0.0 * w,
                    y: y + 14.0 * gs,
                    spans: vec![TextSpan::new(note.clone(), [1.0, 0.85, 0.4, 1.0])],
                    scale: fs,
                    centered: false,
                    shadow: true,
                });
            }
        }

        // Clickable and hoverable text.
        let over_text = style_at(&self.regions, cursor);
        if let Some(style) = &over_text {
            if let Some(hover) = &style.hover_event {
                push_hover_tooltip(
                    elements,
                    hover,
                    cursor,
                    screen_w,
                    screen_h,
                    gs,
                    advanced_tooltips,
                    bindings,
                    width0,
                );
            }
            if clicked && let Some(event) = style.click_event.clone() {
                self.click(&event, &mut out);
            }
        }
        out
    }

    /// The click event of the text at `cursor`, for the tests.
    #[cfg(test)]
    fn click_event_at(&self, cursor: (f32, f32)) -> bool {
        style_at(&self.regions, cursor).is_some()
    }
}

/// The two panes of `BookEditScreen`.
enum EditPane {
    Pages,
    Sign,
}

/// What a frame of the editor asks of the app.
#[derive(Debug, Default, PartialEq)]
pub struct EditOutput {
    /// Close without saving (Escape).
    pub cancel: bool,
    /// Send `edit_book` with these pages and title, then close.
    pub save: Option<(Vec<String>, Option<String>)>,
    pub turned: bool,
}

/// `BookEditScreen` and `BookSignScreen`.
pub struct BookEdit {
    pages: Vec<String>,
    page: usize,
    field: MultilineField,
    pane: EditPane,
    title: String,
    title_cursor: usize,
    /// The inventory slot the book is in: the selected hotbar slot, or 40.
    pub slot: i32,
    author: String,
    started: Instant,
    /// Eternal: undo and redo.
    history: History,
    /// Eternal: a key turned the page, which sounds on the next frame.
    key_turned: bool,
}

impl BookEdit {
    /// The constructor: the book's pages, or one empty one.
    pub fn new(slot: i32, mut pages: Vec<String>, author: String) -> Self {
        if pages.is_empty() {
            pages.push(String::new());
        }
        let mut edit = Self {
            pages,
            page: 0,
            field: MultilineField::new(PAGE_LENGTH, Some(EDIT_LINES)),
            pane: EditPane::Pages,
            title: String::new(),
            title_cursor: 0,
            slot,
            author,
            started: Instant::now(),
            history: History::default(),
            key_turned: false,
        };
        edit.load_page(&|s| s.chars().count() as f32 * 6.0);
        edit
    }

    /// `updatePageContent`.
    fn load_page(&mut self, width: &dyn Fn(&str) -> f32) {
        self.field.set_width(TEXT_WIDTH, width);
        let text = self.pages[self.page].clone();
        self.field.set_value(&text, width);
    }

    /// The page counter's text, for the harness.
    #[cfg(feature = "test-harness")]
    pub fn counter(&self) -> String {
        format!("Page {} of {}", self.page + 1, self.pages.len())
    }

    /// Eternal: the book as it is, for undo.
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            pages: self.pages.clone(),
            page: self.page,
            cursor: self.field.cursor(),
        }
    }

    /// Eternal: puts a snapshot back.
    fn restore(&mut self, snap: Snapshot, width: &dyn Fn(&str) -> f32) {
        self.pages = snap.pages;
        self.page = snap.page.min(self.pages.len() - 1);
        self.load_page(width);
        self.field.seek_cursor_to(snap.cursor);
    }

    /// Eternal: a new empty page after this one.
    fn insert_page(&mut self, width: &dyn Fn(&str) -> f32) {
        if self.pages.len() >= MAX_PAGES {
            return;
        }
        self.history.record(self.snapshot(), false);
        self.pages.insert(self.page + 1, String::new());
        self.page += 1;
        self.load_page(width);
        self.key_turned = true;
    }

    /// Eternal: removes this page; the last one left is emptied.
    fn delete_page(&mut self, width: &dyn Fn(&str) -> f32) {
        self.history.record(self.snapshot(), false);
        if self.pages.len() > 1 {
            self.pages.remove(self.page);
            self.page = self.page.min(self.pages.len() - 1);
        } else {
            self.pages[0].clear();
        }
        self.load_page(width);
        self.key_turned = true;
    }

    /// Eternal: Alt+Home and Alt+End, PageUp and PageDown go to pages;
    /// Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z undo and redo; Ctrl+Insert adds a
    /// page. Whether the key was one of these.
    fn shortcut(&mut self, event: &TextInputEvent, width: &dyn Fn(&str) -> f32) -> bool {
        use winit::keyboard::KeyCode;
        let TextInputEvent::Key { code, mods } = event else {
            return false;
        };
        let ctrl = mods.edit_shortcut();
        match code {
            KeyCode::PageDown => self.key_turned |= self.turn(true, width),
            KeyCode::PageUp => self.key_turned |= self.turn(false, width),
            KeyCode::Home | KeyCode::End if mods.alt => {
                let target = if *code == KeyCode::Home {
                    0
                } else {
                    self.pages.len() - 1
                };
                if target != self.page {
                    self.page = target;
                    self.load_page(width);
                    self.key_turned = true;
                }
            }
            KeyCode::KeyZ if ctrl && !mods.shift => {
                if let Some(snap) = self.history.undo(self.snapshot()) {
                    self.restore(snap, width);
                }
            }
            KeyCode::KeyY | KeyCode::KeyZ if ctrl => {
                if let Some(snap) = self.history.redo(self.snapshot()) {
                    self.restore(snap, width);
                }
            }
            KeyCode::Insert if ctrl => self.insert_page(width),
            _ => return false,
        }
        true
    }

    #[cfg(test)]
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    #[cfg(feature = "test-harness")]
    pub fn is_signing(&self) -> bool {
        matches!(self.pane, EditPane::Sign)
    }

    /// The pages without their empty trailing ones (`eraseEmptyTrailingPages`).
    fn trimmed_pages(&self) -> Vec<String> {
        let mut pages = self.pages.clone();
        while pages.last().is_some_and(String::is_empty) {
            pages.pop();
        }
        pages
    }

    /// `keyPressed` and `charTyped` for the pane that has the keyboard.
    /// `width` is `Font.width` in gui units.
    pub fn handle_text_input(
        &mut self,
        events: &[TextInputEvent],
        width: &dyn Fn(&str) -> f32,
    ) -> Option<(Vec<String>, Option<String>)> {
        for event in events {
            match self.pane {
                EditPane::Pages => {
                    self.field.set_width(TEXT_WIDTH, width);
                    // Eternal: the page keys, undo and redo.
                    if self.shortcut(event, width) {
                        continue;
                    }
                    let before = self.snapshot();
                    if self.field.handle(event, &mut SystemClipboard, width) {
                        self.pages[self.page] = self.field.value().to_owned();
                        if self.pages[self.page] != before.pages[self.page] {
                            let typed = matches!(event, TextInputEvent::Char(_));
                            self.history.record(before, typed);
                        }
                    }
                }
                EditPane::Sign => {
                    use winit::keyboard::KeyCode;
                    match event {
                        TextInputEvent::Char(c) => {
                            if *c >= ' ' && *c != '\u{7f}' && *c != '\u{a7}' {
                                let at = self.title_cursor;
                                if self.title.chars().count() < TITLE_BOX_LENGTH {
                                    self.title.insert(at, *c);
                                    self.title_cursor += c.len_utf8();
                                }
                            }
                        }
                        TextInputEvent::Key { code, .. } => match code {
                            KeyCode::Backspace => {
                                if let Some((at, _)) =
                                    self.title[..self.title_cursor].char_indices().next_back()
                                {
                                    self.title.remove(at);
                                    self.title_cursor = at;
                                }
                            }
                            KeyCode::Delete => {
                                if self.title_cursor < self.title.len() {
                                    self.title.remove(self.title_cursor);
                                }
                            }
                            KeyCode::ArrowLeft => {
                                if let Some((at, _)) =
                                    self.title[..self.title_cursor].char_indices().next_back()
                                {
                                    self.title_cursor = at;
                                }
                            }
                            KeyCode::ArrowRight => {
                                if let Some(c) = self.title[self.title_cursor..].chars().next() {
                                    self.title_cursor += c.len_utf8();
                                }
                            }
                            KeyCode::Home => self.title_cursor = 0,
                            KeyCode::End => self.title_cursor = self.title.len(),
                            // `BookSignScreen.keyPressed`: Enter signs.
                            KeyCode::Enter | KeyCode::NumpadEnter
                                if !self.title.trim().is_empty() =>
                            {
                                return Some((self.trimmed_pages(), Some(self.title.clone())));
                            }
                            _ => {}
                        },
                    }
                }
            }
        }
        None
    }

    /// `pageBack` and `pageForward`; the latter appends a page at the end.
    fn turn(&mut self, forward: bool, width: &dyn Fn(&str) -> f32) -> bool {
        if forward {
            if self.page + 1 >= self.pages.len() && self.pages.len() < MAX_PAGES {
                self.pages.push(String::new());
            }
            if self.page + 1 < self.pages.len() {
                self.page += 1;
            } else {
                return false;
            }
        } else if self.page > 0 {
            self.page -= 1;
        } else {
            return false;
        }
        self.load_page(width);
        true
    }

    /// Draws the screen and takes this frame's clicks.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        elements: &mut Vec<MenuElement>,
        screen_w: f32,
        screen_h: f32,
        gs: f32,
        cursor: (f32, f32),
        clicked: bool,
        width: &dyn Fn(&str) -> f32,
    ) -> EditOutput {
        let mut out = EditOutput::default();
        // `Screen.extractBackground` over a world: blurred, then dimmed.
        elements.push(MenuElement::BlurBackground);
        common::push_menu_background(elements, screen_w, screen_h);
        let left = BookView::left(screen_w, gs);
        let top = 2.0;
        let to_px = |x: f32, y: f32| ((left + x) * gs, (top + y) * gs);
        let (bx, by) = to_px(0.0, 0.0);
        elements.push(MenuElement::Image {
            x: bx,
            y: by,
            w: IMAGE * gs,
            h: IMAGE * gs,
            sprite: SpriteId::BookBackground,
            tint: common::WHITE,
        });
        let fs = FONT_SIZE * gs;
        let gui_w = common::gui_size(screen_w, gs);
        let half = (gui_w / 2.0).floor();
        let menu_top = (top + IMAGE + 2.0) * gs;
        let text = |elements: &mut Vec<MenuElement>, s: &str, x: f32, y: f32, color| {
            let (x, y) = to_px(x, y);
            elements.push(MenuElement::McText {
                x,
                y,
                spans: vec![TextSpan::new(s.to_owned(), color)],
                scale: fs,
                centered: false,
                shadow: false,
            });
        };
        let tr = |key: &'static str, fallback: &'static str| {
            crate::lang::translate(key).unwrap_or(fallback)
        };

        if let EditPane::Sign = self.pane {
            // `BookSignScreen.extractRenderState`.
            let label = tr("book.editTitle", "Enter Book Title:");
            text(
                elements,
                label,
                36.0 + (TEXT_WIDTH - width(label)) / 2.0,
                // `BookSignScreen`'s y values are from the screen's top.
                32.0,
                BLACK,
            );
            let shown = &self.title;
            let caret = caret_visible(self.started);
            let before = &shown[..self.title_cursor];
            let x0 = 36.0 + (TEXT_WIDTH - width(shown)) / 2.0;
            text(elements, shown, x0, 54.0, BLACK);
            if caret {
                let (cx, cy) = to_px(x0 + width(before), 54.0);
                elements.push(MenuElement::Rect {
                    x: cx,
                    y: cy - gs,
                    w: gs,
                    h: 10.0 * gs,
                    corner_radius: 0.0,
                    color: BLACK,
                });
            }
            let by_author = tr("book.byAuthor", "by %1$s").replace("%1$s", &self.author);
            text(
                elements,
                &by_author,
                36.0 + (TEXT_WIDTH - width(&by_author)) / 2.0,
                70.0,
                DARK_GRAY,
            );
            let warning = tr(
                "book.finalizeWarning",
                "Note! When you sign the book, it will no longer be editable.",
            );
            let spans = vec![TextSpan::new(warning.to_owned(), BLACK)];
            for (row, line) in wrap_spans(&spans, TEXT_WIDTH, &|s| {
                width(&s.iter().map(|s| s.text.as_str()).collect::<String>())
            })
            .iter()
            .enumerate()
            {
                let line: String = line.iter().map(|s| s.text.as_str()).collect();
                text(elements, &line, 36.0, 80.0 + row as f32 * 9.0, BLACK);
            }
            let sign = tr("book.finalizeButton", "Sign and Close");
            let cancel = tr("gui.cancel", "Cancel");
            let can_sign = !self.title.trim().is_empty();
            let sign_hover = push_button(
                elements,
                cursor,
                (half - 100.0) * gs,
                menu_top,
                98.0 * gs,
                20.0 * gs,
                gs,
                fs,
                sign,
                can_sign,
            );
            let cancel_hover = push_button(
                elements,
                cursor,
                (half + 2.0) * gs,
                menu_top,
                98.0 * gs,
                20.0 * gs,
                gs,
                fs,
                cancel,
                true,
            );
            if clicked && sign_hover && can_sign {
                out.save = Some((self.trimmed_pages(), Some(self.title.clone())));
            } else if clicked && cancel_hover {
                self.pane = EditPane::Pages;
            }
            return out;
        }

        // The page counter, then the text.
        let indicator = tr("book.pageIndicator", "Page %1$s of %2$s")
            .replace("%1$s", &(self.page + 1).to_string())
            .replace("%2$s", &self.pages.len().to_string());
        text(elements, &indicator, 148.0 - width(&indicator), 16.0, BLACK);
        // Eternal: how much of the page's 1024 characters is used.
        let used = format!("{}/{PAGE_LENGTH}", self.field.value().chars().count());
        text(elements, &used, 36.0, 16.0, DARK_GRAY);
        out.turned |= std::mem::take(&mut self.key_turned);
        self.field.set_width(TEXT_WIDTH, width);
        // Eternal: a click in the text puts the caret there.
        if clicked {
            let (tx, ty) = to_px(35.0, 30.0);
            let (rx, ry) = (cursor.0 - tx, cursor.1 - ty);
            if rx >= 0.0 && ry >= 0.0 && rx < TEXT_WIDTH * gs && ry < (EDIT_LINES as f32) * 9.0 * gs
            {
                self.field.set_selecting(false);
                self.field
                    .seek_cursor_to_point(rx / gs, ry / gs, 9.0, width);
            }
        }
        let (cursor_pos, (sel_from, sel_to)) = (self.field.cursor(), self.field.selection());
        let value = self.field.value().to_owned();
        for (row, &(begin, end)) in self.field.lines().iter().enumerate() {
            let y = 30.0 + row as f32 * 9.0;
            let line = &value[begin..end];
            if self.field.has_selection() && sel_from < end.max(begin + 1) && sel_to > begin {
                let from = sel_from.max(begin);
                let to = sel_to.min(end);
                let x0 = 35.0 + width(&value[begin..from]);
                let x1 =
                    35.0 + width(&value[begin..to.max(from)]) + if to > end { 3.0 } else { 0.0 };
                let (rx, ry) = to_px(x0, y);
                elements.push(MenuElement::Rect {
                    x: rx,
                    y: ry,
                    w: (x1 - x0) * gs,
                    h: 9.0 * gs,
                    corner_radius: 0.0,
                    color: FIELD_SELECTION,
                });
            }
            text(elements, line, 35.0, y, BLACK);
            if cursor_pos >= begin
                && cursor_pos <= end
                && self.field.line_at_cursor() == row
                && self.field.caret_visible()
            {
                let x = 35.0 + width(&value[begin..cursor_pos]);
                if cursor_pos == end && cursor_pos == value.len() {
                    text(elements, "_", x, y, BLACK);
                } else {
                    let (cx, cy) = to_px(x, y);
                    elements.push(MenuElement::Rect {
                        x: cx,
                        y: cy - gs,
                        w: gs,
                        h: 10.0 * gs,
                        corner_radius: 0.0,
                        color: BLACK,
                    });
                }
            }
        }

        for (visible, x, forward) in [
            (self.page > 0, 43.0, false),
            (self.page + 1 < MAX_PAGES, 116.0, true),
        ] {
            if !visible {
                continue;
            }
            let (px, py) = to_px(x, 157.0);
            let rect = [px, py, 23.0 * gs, 13.0 * gs];
            let hovered = hit_test(cursor, rect);
            let sprite = match (forward, hovered) {
                (true, false) => SpriteId::BookPageForward,
                (true, true) => SpriteId::BookPageForwardHighlighted,
                (false, false) => SpriteId::BookPageBackward,
                (false, true) => SpriteId::BookPageBackwardHighlighted,
            };
            elements.push(MenuElement::Image {
                x: px,
                y: py,
                w: rect[2],
                h: rect[3],
                sprite,
                tint: common::WHITE,
            });
            if clicked && hovered && self.turn(forward, width) {
                out.turned = true;
            }
        }

        let sign = tr("book.signButton", "Sign");
        let done = tr("gui.done", "Done");
        let sign_hover = push_button(
            elements,
            cursor,
            (half - 100.0) * gs,
            menu_top,
            98.0 * gs,
            20.0 * gs,
            gs,
            fs,
            sign,
            true,
        );
        let done_hover = push_button(
            elements,
            cursor,
            (half + 2.0) * gs,
            menu_top,
            98.0 * gs,
            20.0 * gs,
            gs,
            fs,
            done,
            true,
        );
        // Eternal: a second row, for pages.
        let row2 = menu_top + 22.0 * gs;
        let insert_hover = push_button(
            elements,
            cursor,
            (half - 100.0) * gs,
            row2,
            98.0 * gs,
            20.0 * gs,
            gs,
            fs,
            "Insert Page",
            self.pages.len() < MAX_PAGES,
        );
        let delete_hover = push_button(
            elements,
            cursor,
            (half + 2.0) * gs,
            row2,
            98.0 * gs,
            20.0 * gs,
            gs,
            fs,
            "Delete Page",
            true,
        );
        if clicked && sign_hover {
            self.pane = EditPane::Sign;
            self.title_cursor = self.title.len();
        } else if clicked && done_hover {
            out.save = Some((self.trimmed_pages(), None));
        } else if clicked && insert_hover {
            self.insert_page(width);
            out.turned |= std::mem::take(&mut self.key_turned);
        } else if clicked && delete_hover {
            self.delete_page(width);
            out.turned |= std::mem::take(&mut self.key_turned);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(s: &str) -> f32 {
        s.chars().count() as f32 * 6.0
    }

    fn pages(n: usize) -> Vec<Component> {
        (0..n)
            .map(|i| Component::text(format!("page {i}")))
            .collect()
    }

    #[test]
    fn a_held_book_turns_within_its_pages() {
        let mut view = BookView::new(pages(3), false);
        let mut out = BookOutput::default();
        view.turn(false, &mut out);
        assert_eq!(view.page, 0);
        view.turn(true, &mut out);
        view.turn(true, &mut out);
        view.turn(true, &mut out);
        assert_eq!(view.page, 2);
        assert!(out.turned && out.lectern_button.is_none());
    }

    #[test]
    fn a_lectern_asks_the_server_to_turn() {
        let mut view = BookView::new(pages(3), true);
        let mut out = BookOutput::default();
        view.turn(true, &mut out);
        assert_eq!(out.lectern_button, Some(2));
        view.click(&ClickEvent::ChangePage(3), &mut out);
        assert_eq!(out.lectern_button, Some(102));
        assert_eq!(view.page, 0);
    }

    #[test]
    fn click_events_run_a_command_and_change_a_held_page() {
        let mut view = BookView::new(pages(3), false);
        let mut out = BookOutput::default();
        view.click(&ClickEvent::ChangePage(3), &mut out);
        assert_eq!(view.page, 2);
        let mut out = BookOutput::default();
        view.click(&ClickEvent::RunCommand("/say hi".into()), &mut out);
        assert_eq!(out.command.as_deref(), Some("/say hi"));
        assert!(!out.close);
        let mut out = BookOutput::default();
        view.click(&ClickEvent::OpenUrl("https://example.com".into()), &mut out);
        assert_eq!(out.url.as_deref(), Some("https://example.com"));
        assert!(!view.click_event_at((0.0, 0.0)));
    }

    #[test]
    fn the_editor_appends_pages_and_drops_empty_trailing_ones() {
        let mut edit = BookEdit::new(0, vec!["one".into()], "me".into());
        assert!(edit.turn(true, &width));
        assert_eq!(edit.page_count(), 2);
        assert!(edit.turn(true, &width));
        assert_eq!(edit.page_count(), 3);
        assert_eq!(edit.trimmed_pages(), vec!["one".to_owned()]);
        let typed = [TextInputEvent::Char('x')];
        edit.handle_text_input(&typed, &width);
        assert_eq!(edit.trimmed_pages(), vec!["one", "", "x"]);
    }

    #[test]
    fn signing_needs_a_title_and_caps_it_at_fifteen_characters() {
        let mut edit = BookEdit::new(3, vec!["text".into()], "me".into());
        edit.pane = EditPane::Sign;
        let enter = TextInputEvent::Key {
            code: winit::keyboard::KeyCode::Enter,
            mods: crate::ui::text_edit::KeyMods {
                shift: false,
                ctrl: false,
                alt: false,
                super_key: false,
            },
        };
        assert!(edit.handle_text_input(&[enter], &width).is_none());
        let chars: Vec<_> = "a very long book title"
            .chars()
            .map(TextInputEvent::Char)
            .collect();
        edit.handle_text_input(&chars, &width);
        assert_eq!(edit.title.chars().count(), TITLE_BOX_LENGTH);
        let enter = TextInputEvent::Key {
            code: winit::keyboard::KeyCode::Enter,
            mods: crate::ui::text_edit::KeyMods {
                shift: false,
                ctrl: false,
                alt: false,
                super_key: false,
            },
        };
        let (pages, title) = edit.handle_text_input(&[enter], &width).expect("signs");
        assert_eq!(pages, vec!["text".to_owned()]);
        assert_eq!(title.as_deref(), Some("a very long boo"));
    }
}
