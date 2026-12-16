//! Eternal: the book screens. `BookView` is vanilla `BookViewScreen` (a
//! written book in hand, or the book on a lectern as `LecternScreen`), and
//! `BookEdit` is `BookEditScreen` with its `BookSignScreen`.

use std::time::{Duration, Instant};

use eternal_input::chat_component::{ClickEvent, Component, ComponentText};
use eternal_input::input::KeyBindings;
use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use eternal_text::text::{TextSpan, format_component_spans};
use pomme_item::ItemStack;
use pomme_item::components::{WritableBookContent, WrittenBookContent};

use crate::ui::book_extras::{self, Found, History, Snapshot};
use crate::ui::book_files;
use crate::ui::book_format::{self, Format};
use crate::ui::book_spread::{self as spread};
use crate::ui::chat::{StyleHitRegion, push_hit_regions, push_hover_tooltip, style_at, wrap_spans};
use crate::ui::common::{self, FIELD_SELECTION, FONT_SIZE, hit_test, push_button};
use crate::ui::text_edit::{
    ClipboardAccess, MultilineField, SystemClipboard, TextInputEvent, caret_visible, split_lines,
};

/// `BookViewScreen.TEXT_WIDTH`.
const TEXT_WIDTH: f32 = spread::TEXT_WIDTH;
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
    /// Eternal: the wrapped lines of the left and the right page.
    lines: [Vec<Vec<TextSpan>>; 2],
    regions: Vec<StyleHitRegion>,
    /// Eternal: Ctrl+F's search text, while the box is open.
    search: Option<String>,
    /// Eternal: what the last search found.
    search_note: Option<String>,
    /// Eternal: what keys asked for since the last frame.
    pending: BookOutput,
    started: Instant,
    /// Eternal: where exports go, whether they keep the codes, and what the
    /// last one said.
    dir: Option<std::path::PathBuf>,
    keep_formatting: bool,
    note: Option<String>,
}

impl BookView {
    pub fn new(pages: Vec<Component>, lectern: bool) -> Self {
        Self {
            pages,
            page: 0,
            lectern,
            cached: None,
            lines: [Vec::new(), Vec::new()],
            regions: Vec::new(),
            search: None,
            search_note: None,
            pending: BookOutput::default(),
            started: Instant::now(),
            dir: None,
            keep_formatting: true,
            note: None,
        }
    }

    /// Eternal: the search box has the keyboard.
    pub fn searching(&self) -> bool {
        self.search.is_some()
    }

    /// Eternal: Escape closes the search box before the screen. Whether it
    /// did.
    pub fn escape(&mut self) -> bool {
        self.search.take().is_some()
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
        // The last spread: its left page is the last even page.
        let page = if first {
            1
        } else {
            (self.pages.len().max(1) as i32 - 1) / 2 * 2 + 1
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

    /// `pageBack` and `pageForward` on a held book, two pages at a time; a
    /// lectern asks the server, which keeps the page for everyone.
    fn turn(&mut self, forward: bool, out: &mut BookOutput) {
        let target = if forward {
            if self.page + 2 >= self.pages.len() {
                return;
            }
            self.page + 2
        } else {
            if self.page == 0 {
                return;
            }
            self.page.saturating_sub(2)
        };
        if self.lectern {
            // `LecternMenu` takes `100 + page` as a jump to that page.
            out.lectern_button = Some(100 + target as i32);
        } else {
            self.page = target;
            out.turned = true;
        }
    }

    /// `handleClickEvent`.
    fn click(&mut self, event: &ClickEvent, out: &mut BookOutput) {
        match event {
            ClickEvent::ChangePage(page) => {
                // `forcePage`: a lectern asks the server for 100 + page. The
                // spread starts on an even page, so the page asked for is
                // on it, left or right.
                let page = ((page - 1).max(0)) & !1;
                if self.lectern {
                    if (page as usize) < self.pages.len() {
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

    /// Eternal: writes the pages to a text file in `books/`.
    fn export(&mut self) {
        let Some(dir) = self.dir.clone() else {
            return;
        };
        let texts: Vec<String> = self
            .pages
            .iter()
            .map(|page| book_format::from_spans(&format_component_spans(page, BLACK), BLACK))
            .collect();
        let text = book_files::export_text(&texts, self.keep_formatting);
        self.note = Some(match book_files::write_export(&dir, "book", &text) {
            Ok(path) => format!(
                "Saved books/{}",
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            ),
            Err(error) => format!("Could not save: {error}"),
        });
    }

    /// Eternal: where the exports go, and the toggle for the codes.
    pub fn set_dir(&mut self, game_dir: &std::path::Path) {
        if self.dir.is_none() {
            self.dir = Some(book_files::books_dir(game_dir));
        }
    }

    /// Draws both pages and takes this frame's input. `may_build` shows a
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
        let left = spread::left(screen_w, gs);
        let top = 2.0;
        let to_px = |x: f32, y: f32| ((left + x) * gs, (top + y) * gs);
        spread::push_background(elements, left, top, gs);

        // Wrapped to 114 under `PAGE_TEXT_STYLE`: black, no shadow.
        if self.cached != Some(self.page) {
            self.cached = Some(self.page);
            for side in 0..2 {
                self.lines[side] = match self.pages.get(self.page + side) {
                    Some(page) => {
                        wrap_spans(&format_component_spans(page, BLACK), TEXT_WIDTH, width0)
                    }
                    None => Vec::new(),
                };
            }
        }
        let fs = FONT_SIZE * gs;
        let page_count = self.pages.len().max(1);
        self.regions.clear();
        for side in 0..2 {
            let number = self.page + side;
            if number >= page_count || (self.pages.is_empty() && side > 0) {
                continue;
            }
            let indicator = eternal_text::lang::translate("book.pageIndicator")
                .unwrap_or("Page %1$s of %2$s")
                .replace("%1$s", &(number + 1).to_string())
                .replace("%2$s", &page_count.to_string());
            let indicator = vec![TextSpan::new(indicator, BLACK)];
            // `TextAlignment.RIGHT`, at the page's right text edge.
            let (ix, iy) = to_px(spread::TEXT_X[side] + TEXT_WIDTH - width0(&indicator), 16.0);
            elements.push(MenuElement::McText {
                x: ix,
                y: iy,
                spans: indicator,
                scale: fs,
                centered: false,
                shadow: false,
            });
            for (row, line) in self.lines[side].iter().take(VIEW_LINES).enumerate() {
                let (x, y) = to_px(spread::TEXT_X[side], 30.0 + row as f32 * 9.0);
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
        }

        // The turn buttons, 23x13 at the page's bottom corners.
        let back_visible = self.page > 0;
        let forward_visible = self.page + 2 < page_count;
        for (visible, x, forward) in [
            (back_visible, spread::BACK_X, false),
            (forward_visible, spread::FORWARD_X, true),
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
        let menu_top = (top + spread::IMAGE + 12.0) * gs;
        let done = eternal_text::lang::translate("gui.done").unwrap_or("Done");
        let take = eternal_text::lang::translate("lectern.take_book").unwrap_or("Take Book");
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

        // Eternal: export (with or without the formatting), and the search
        // box or the keys that open it.
        {
            let row = menu_top + 22.0 * gs;
            let x0 = left * gs;
            let export_hover = push_button(
                elements,
                cursor,
                x0,
                row,
                60.0 * gs,
                20.0 * gs,
                gs,
                fs,
                "Export",
                self.dir.is_some(),
            );
            let keep = if self.keep_formatting {
                "Formatting: On"
            } else {
                "Formatting: Off"
            };
            let keep_hover = push_button(
                elements,
                cursor,
                x0 + 62.0 * gs,
                row,
                100.0 * gs,
                20.0 * gs,
                gs,
                fs,
                keep,
                true,
            );
            if clicked && export_hover {
                self.export();
            } else if clicked && keep_hover {
                self.keep_formatting = !self.keep_formatting;
            }
            let y = row + 4.0 * gs;
            let x = (left + 168.0) * gs;
            let (label, color) = match &self.search {
                Some(query) => {
                    let caret = if crate::ui::text_edit::caret_visible(self.started) {
                        "_"
                    } else {
                        ""
                    };
                    elements.push(MenuElement::Rect {
                        x: x - 2.0 * gs,
                        y: y - 2.0 * gs,
                        w: 176.0 * gs,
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
                x,
                y,
                spans: vec![TextSpan::new(label, color)],
                scale: fs,
                centered: false,
                shadow: true,
            });
            let note = self.search_note.clone().or_else(|| self.note.clone());
            if let Some(note) = note {
                let w = width0(&[TextSpan::new(note.clone(), color)]);
                elements.push(MenuElement::McText {
                    x: (left + spread::SPREAD_W / 2.0) * gs - w * gs / 2.0,
                    y: (top + spread::IMAGE + 2.0) * gs,
                    spans: vec![TextSpan::new(note, [1.0, 0.85, 0.4, 1.0])],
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

/// The system clipboard, with the `§` codes left out of what is copied: they
/// mean nothing outside the book.
struct PlainClipboard;

impl ClipboardAccess for PlainClipboard {
    fn get(&mut self) -> String {
        SystemClipboard.get()
    }

    fn set(&mut self, s: &str) {
        SystemClipboard.set(&book_format::strip(s));
    }
}

/// The list of book files an import picks from.
struct Picker {
    files: Vec<String>,
    first: usize,
}

/// Two clicks this close in time and place are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(450);

/// `BookEditScreen` and `BookSignScreen`.
pub struct BookEdit {
    pages: Vec<String>,
    /// The page the caret is in; the one on view beside it is the other of
    /// its pair.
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
    /// Eternal: where books are exported to and imported from.
    dir: Option<std::path::PathBuf>,
    /// Eternal: whether an export keeps the `§` codes.
    keep_formatting: bool,
    /// Eternal: what the last export, import or format said.
    note: Option<(String, Instant)>,
    /// Eternal: the import list, while it is open.
    picker: Option<Picker>,
    /// Eternal: the last click, for double clicks.
    last_click: Option<(Instant, (f32, f32))>,
    /// Eternal: a press in the text that is still held, which selects.
    dragging: bool,
    /// Eternal: the left button is down.
    held: bool,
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
            dir: None,
            keep_formatting: true,
            note: None,
            picker: None,
            last_click: None,
            dragging: false,
            held: false,
        };
        edit.load_page(&|s| s.chars().count() as f32 * 6.0);
        edit
    }

    /// Eternal: the game directory (for `books/`) and whether the left
    /// button is down, as of this frame.
    pub fn set_context(&mut self, game_dir: &std::path::Path, held: bool) {
        if self.dir.is_none() {
            self.dir = Some(book_files::books_dir(game_dir));
        }
        self.held = held;
    }

    /// Eternal: Escape closes the import list or the signing pane before
    /// the screen. Whether it did.
    pub fn escape(&mut self) -> bool {
        if self.picker.take().is_some() {
            return true;
        }
        if matches!(self.pane, EditPane::Sign) {
            self.pane = EditPane::Pages;
            return true;
        }
        false
    }

    /// `updatePageContent`.
    fn load_page(&mut self, width: &dyn Fn(&str) -> f32) {
        let text = self.pages[self.page].clone();
        let wrap = book_format::wrap_width(width, &text);
        self.field.set_width(TEXT_WIDTH, &wrap);
        self.field.set_value(&text, &wrap);
    }

    /// Eternal: puts the caret at the point `(x, y)` of the page text, with
    /// the line's style counted in the widths.
    fn seek_point(&mut self, x: f32, y: f32, width: &dyn Fn(&str) -> f32) {
        let lines = self.field.lines();
        let row = ((y / 9.0).floor() as i32).clamp(0, lines.len() as i32 - 1) as usize;
        let prefix = book_format::prefix_at(self.field.value(), lines[row].0);
        self.field
            .seek_cursor_to_point(x, y, 9.0, &|s| width(&format!("{prefix}{s}")));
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

    fn say(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), Instant::now()));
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

    /// Eternal: applies a format to the selected text, as `§` codes in the
    /// page. A page holds 1024 characters with the codes counted, so a change
    /// that does not fit is refused.
    fn format_selection(&mut self, format: Format, width: &dyn Fn(&str) -> f32) {
        if !self.field.has_selection() {
            return;
        }
        let (from, to) = self.field.selection();
        let before = self.snapshot();
        let Some((text, start, end)) = book_format::apply(self.field.value(), from, to, format)
        else {
            return;
        };
        if text == self.field.value() {
            return;
        }
        if self
            .field
            .replace_all(&text, start, end, &book_format::wrap_width(width, &text))
        {
            self.pages[self.page] = text;
            self.history.record(before, false);
        } else {
            self.say("No room on the page for that");
        }
    }

    /// Eternal: moves the caret and selection out of the middle of a code,
    /// and drops a stray `§`. `forward` picks which way out.
    fn tidy(&mut self, forward: bool, width: &dyn Fn(&str) -> f32) {
        let text = self.field.value().to_owned();
        let (cursor, anchor) = (self.field.cursor(), self.field.anchor());
        let mut marks = [cursor, anchor];
        let fixed = book_format::tidy(&text, &mut marks, forward);
        if fixed != text {
            if self.field.replace_all(
                &fixed,
                marks[1],
                marks[0],
                &book_format::wrap_width(width, &fixed),
            ) {
                self.pages[self.page] = fixed;
            }
        } else if marks != [cursor, anchor] {
            self.field.set_selection(marks[1], marks[0]);
        }
    }

    /// Eternal: Alt+Home and Alt+End, PageUp and PageDown go to pages;
    /// Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z undo and redo; Ctrl+Insert adds a
    /// page; Ctrl+B, Ctrl+I and Ctrl+U format the selection. Whether the key
    /// was one of these.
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
            KeyCode::KeyB if ctrl => self.format_selection(Format::Bold, width),
            KeyCode::KeyI if ctrl => self.format_selection(Format::Italic, width),
            KeyCode::KeyU if ctrl => self.format_selection(Format::Underline, width),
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
                    use winit::keyboard::KeyCode;
                    // The import list takes the arrows.
                    if let Some(picker) = &mut self.picker {
                        if let TextInputEvent::Key { code, .. } = event {
                            match code {
                                KeyCode::ArrowDown => {
                                    picker.first = (picker.first + 1).min(
                                        picker.files.len().saturating_sub(spread::PICKER_ROWS),
                                    );
                                }
                                KeyCode::ArrowUp => picker.first = picker.first.saturating_sub(1),
                                _ => {}
                            }
                        }
                        continue;
                    }
                    // Eternal: the page keys, undo and redo, formatting.
                    if self.shortcut(event, width) {
                        continue;
                    }
                    let before = self.snapshot();
                    let wrap = book_format::wrap_width(width, self.field.value());
                    if self.field.handle(event, &mut PlainClipboard, &wrap) {
                        self.pages[self.page] = self.field.value().to_owned();
                        let backwards = matches!(
                            event,
                            TextInputEvent::Key {
                                code: KeyCode::ArrowLeft | KeyCode::Home | KeyCode::Backspace,
                                ..
                            }
                        );
                        self.tidy(!backwards, width);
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

    /// `pageBack` and `pageForward`, a spread at a time; going forward adds
    /// the pages that are not there yet.
    fn turn(&mut self, forward: bool, width: &dyn Fn(&str) -> f32) -> bool {
        let left = self.page & !1;
        let target = if forward {
            if left + 2 >= MAX_PAGES {
                return false;
            }
            while self.pages.len() <= left + 2 {
                self.pages.push(String::new());
            }
            left + 2
        } else if left >= 2 {
            left - 2
        } else {
            return false;
        };
        self.page = target;
        self.load_page(width);
        true
    }

    /// Eternal: puts the caret in page `index`, which is on view.
    fn focus(&mut self, index: usize, width: &dyn Fn(&str) -> f32) {
        if index != self.page {
            self.page = index;
            self.load_page(width);
        }
    }

    /// Eternal: the whole book as a text file in `books/`.
    fn export(&mut self) {
        let Some(dir) = self.dir.clone() else {
            return;
        };
        let text = book_files::export_text(&self.trimmed_pages(), self.keep_formatting);
        let note = match book_files::write_export(&dir, "book", &text) {
            Ok(path) => format!(
                "Saved books/{}",
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            ),
            Err(error) => format!("Could not save: {error}"),
        };
        self.say(note);
    }

    /// Eternal: replaces the book with the pages of a file.
    fn import(&mut self, name: &str, width: &dyn Fn(&str) -> f32) {
        let Some(dir) = self.dir.clone() else {
            return;
        };
        match book_files::read_file(&dir, name) {
            Ok(text) => {
                let limits = book_files::Limits {
                    chars: PAGE_LENGTH,
                    lines: EDIT_LINES,
                    width: TEXT_WIDTH,
                    pages: MAX_PAGES,
                };
                let pages = book_files::split_into_pages(
                    &text,
                    limits,
                    &book_format::wrap_width(width, &text),
                );
                self.history.record(self.snapshot(), false);
                let count = pages.len();
                self.pages = pages;
                self.page = 0;
                self.load_page(width);
                self.key_turned = true;
                self.say(format!("Imported {count} page(s)"));
            }
            Err(error) => self.say(format!("Could not read: {error}")),
        }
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
        let left = spread::left(screen_w, gs);
        let top = 2.0;
        let to_px = |x: f32, y: f32| ((left + x) * gs, (top + y) * gs);
        spread::push_background(elements, left, top, gs);
        let fs = FONT_SIZE * gs;
        let gui_w = common::gui_size(screen_w, gs);
        let half = (gui_w / 2.0).floor();
        let menu_top = (top + spread::IMAGE + 12.0) * gs;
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
            eternal_text::lang::translate(key).unwrap_or(fallback)
        };
        if self
            .note
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(6))
        {
            self.note = None;
        }

        if let EditPane::Sign = self.pane {
            return self.build_sign(elements, cursor, clicked, width, left, top, gs, half);
        }

        // Which two pages are on view.
        let first = self.page & !1;
        out.turned |= std::mem::take(&mut self.key_turned);
        let import_open = self.picker.is_some();
        let page_click = clicked && !import_open;
        let text_rect = |side: usize| {
            let (x, y) = to_px(spread::TEXT_X[side], 30.0);
            [x, y, TEXT_WIDTH * gs, EDIT_LINES as f32 * 9.0 * gs]
        };

        // The toolbar over a selection.
        let mut toolbar: Option<[f32; 4]> = None;
        if self.field.has_selection() && !import_open {
            let (from, to) = self.field.selection();
            let value = self.field.value();
            let lines = self.field.lines();
            let row_of = |at: usize| {
                lines
                    .iter()
                    .position(|&(b, e)| at >= b && at <= e)
                    .unwrap_or(lines.len() - 1)
            };
            let (first_row, last_row) = (row_of(from), row_of(to));
            let b = lines[first_row].0.min(from);
            let x = spread::TEXT_X[self.page & 1]
                + width(&format!(
                    "{}{}",
                    book_format::prefix_at(value, b),
                    &value[b..from]
                ));
            let (px, py) = to_px(x, 30.0 + first_row as f32 * 9.0);
            let (_, bottom) = to_px(x, 30.0 + (last_row + 1) as f32 * 9.0);
            toolbar = Some(spread::toolbar_rect(
                px,
                py,
                bottom,
                gs,
                (screen_w, screen_h),
            ));
        }
        let over_toolbar = toolbar.is_some_and(|rect| hit_test(cursor, rect));

        // Clicks: put the caret in a page, double click a word, drag a range.
        if page_click && !over_toolbar {
            for side in 0..2 {
                let rect = text_rect(side);
                if !hit_test(cursor, rect) {
                    continue;
                }
                let index = first + side;
                if index >= self.pages.len() {
                    if index >= MAX_PAGES {
                        break;
                    }
                    while self.pages.len() <= index {
                        self.pages.push(String::new());
                    }
                }
                self.focus(index, width);
                let (rx, ry) = ((cursor.0 - rect[0]) / gs, (cursor.1 - rect[1]) / gs);
                self.field.set_selecting(false);
                self.seek_point(rx, ry, width);
                let now = Instant::now();
                let double = self.last_click.is_some_and(|(at, (x, y))| {
                    now - at < DOUBLE_CLICK
                        && (x - cursor.0).abs() < 4.0
                        && (y - cursor.1).abs() < 4.0
                });
                if double {
                    let (a, b) = book_format::word_range(self.field.value(), self.field.cursor());
                    self.field.set_selection(a, b);
                    self.dragging = false;
                    self.last_click = None;
                } else {
                    self.dragging = true;
                    self.last_click = Some((now, cursor));
                }
                self.tidy(true, width);
                break;
            }
        } else if !self.held {
            self.dragging = false;
        } else if self.dragging && !import_open {
            let rect = text_rect(self.page & 1);
            let (rx, ry) = ((cursor.0 - rect[0]) / gs, (cursor.1 - rect[1]) / gs);
            self.field.set_selecting(true);
            self.seek_point(rx, ry, width);
            self.field.set_selecting(false);
            self.tidy(true, width);
        }

        // The pages.
        let (cursor_pos, (sel_from, sel_to)) = (self.field.cursor(), self.field.selection());
        let value = self.field.value().to_owned();
        let counted = self.pages.len();
        for side in 0..2 {
            let index = first + side;
            if index >= counted {
                continue;
            }
            let x0 = spread::TEXT_X[side];
            let indicator = tr("book.pageIndicator", "Page %1$s of %2$s")
                .replace("%1$s", &(index + 1).to_string())
                .replace("%2$s", &counted.to_string());
            text(
                elements,
                &indicator,
                x0 + TEXT_WIDTH - width(&indicator),
                16.0,
                BLACK,
            );
            // Eternal: how much of the page's 1024 characters is used,
            // codes counted.
            let page_text: &str = if index == self.page {
                &value
            } else {
                &self.pages[index]
            };
            let used = format!("{}/{PAGE_LENGTH}", page_text.chars().count());
            text(elements, &used, x0, 16.0, DARK_GRAY);
            let lines: Vec<(usize, usize)> = if index == self.page {
                self.field.lines().to_vec()
            } else {
                split_lines(
                    page_text,
                    TEXT_WIDTH,
                    &book_format::wrap_width(width, page_text),
                )
            };
            for (row, &(begin, end)) in lines.iter().enumerate() {
                let y = 30.0 + row as f32 * 9.0;
                let prefix = book_format::prefix_at(page_text, begin);
                let line = &page_text[begin..end];
                if index == self.page
                    && self.field.has_selection()
                    && sel_from < end.max(begin + 1)
                    && sel_to > begin
                {
                    let from = sel_from.max(begin);
                    let to = sel_to.min(end);
                    let a = width(&format!("{prefix}{}", &value[begin..from]));
                    let b = width(&format!("{prefix}{}", &value[begin..to.max(from)]))
                        + if to > end { 3.0 } else { 0.0 };
                    let (rx, ry) = to_px(x0 + a, y);
                    elements.push(MenuElement::Rect {
                        x: rx,
                        y: ry,
                        w: (b - a) * gs,
                        h: 9.0 * gs,
                        corner_radius: 0.0,
                        color: FIELD_SELECTION,
                    });
                }
                text(elements, &format!("{prefix}{line}"), x0, y, BLACK);
                if index == self.page
                    && cursor_pos >= begin
                    && cursor_pos <= end
                    && self.field.line_at_cursor() == row
                    && self.field.caret_visible()
                {
                    let x = x0 + width(&format!("{prefix}{}", &value[begin..cursor_pos]));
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
        }

        for (visible, x, forward) in [
            (first >= 2, spread::BACK_X, false),
            (first + 2 < MAX_PAGES, spread::FORWARD_X, true),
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
            if page_click && hovered && self.turn(forward, width) {
                out.turned = true;
            }
        }

        // Buttons: pages, files, signing.
        let button =
            |elements: &mut Vec<MenuElement>, x: f32, y: f32, w: f32, label: &str, on: bool| {
                push_button(
                    elements,
                    cursor,
                    x * gs,
                    y,
                    w * gs,
                    20.0 * gs,
                    gs,
                    fs,
                    label,
                    on,
                )
            };
        let x0 = half - 167.0;
        let (row1, row2) = (menu_top, menu_top + 22.0 * gs);
        let can_files = self.dir.is_some() && !import_open;
        let insert_hover = button(
            elements,
            x0,
            row1,
            82.0,
            "Insert Page",
            self.pages.len() < MAX_PAGES,
        );
        let delete_hover = button(elements, x0 + 84.0, row1, 82.0, "Delete Page", true);
        let export_hover = button(elements, x0 + 168.0, row1, 82.0, "Export", can_files);
        let import_hover = button(elements, x0 + 252.0, row1, 82.0, "Import", can_files);
        let keep = if self.keep_formatting {
            "Formatting: On"
        } else {
            "Formatting: Off"
        };
        let keep_hover = button(elements, x0, row2, 110.0, keep, true);
        let sign_hover = button(
            elements,
            x0 + 112.0,
            row2,
            110.0,
            tr("book.signButton", "Sign"),
            true,
        );
        let done_hover = button(
            elements,
            x0 + 224.0,
            row2,
            110.0,
            tr("gui.done", "Done"),
            true,
        );
        if let Some((note, _)) = &self.note {
            let w = width(note);
            text(
                elements,
                note,
                spread::SPREAD_W / 2.0 - w / 2.0,
                spread::IMAGE + 2.0,
                [1.0, 0.85, 0.4, 1.0],
            );
        }

        // The toolbar, on top of the page.
        if let Some(rect) = toolbar {
            let (a, b) = self.field.selection();
            let picked =
                spread::push_toolbar(elements, rect, gs, fs, cursor, page_click, &|format| {
                    book_format::has_format(&value, a, b, format)
                });
            if let Some(format) = picked {
                self.format_selection(format, width);
            }
        }

        // The import list, over everything.
        if let Some(picker) = &self.picker {
            let action = spread::push_file_picker(
                elements,
                left,
                top,
                gs,
                fs,
                cursor,
                clicked,
                &picker.files,
                picker.first,
                &|s| width(s) * gs,
            );
            match action {
                spread::PickerAction::Pick(name) => {
                    self.picker = None;
                    self.import(&name, width);
                    out.turned |= std::mem::take(&mut self.key_turned);
                }
                spread::PickerAction::Close => self.picker = None,
                spread::PickerAction::None => {}
            }
            return out;
        }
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
        } else if clicked && export_hover {
            self.export();
        } else if clicked && import_hover {
            if let Some(dir) = &self.dir {
                self.picker = Some(Picker {
                    files: book_files::list_files(dir),
                    first: 0,
                });
            }
        } else if clicked && keep_hover {
            self.keep_formatting = !self.keep_formatting;
        }
        out
    }

    /// `BookSignScreen.extractRenderState`, on the open book: the title and
    /// the author on the left page, what the signed book will look like and
    /// the warning on the right.
    #[allow(clippy::too_many_arguments)]
    fn build_sign(
        &mut self,
        elements: &mut Vec<MenuElement>,
        cursor: (f32, f32),
        clicked: bool,
        width: &dyn Fn(&str) -> f32,
        left: f32,
        top: f32,
        gs: f32,
        half: f32,
    ) -> EditOutput {
        let mut out = EditOutput::default();
        let fs = FONT_SIZE * gs;
        let menu_top = (top + spread::IMAGE + 12.0) * gs;
        let to_px = |x: f32, y: f32| ((left + x) * gs, (top + y) * gs);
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
            eternal_text::lang::translate(key).unwrap_or(fallback)
        };
        let (lx, rx) = (spread::TEXT_X[0], spread::TEXT_X[1]);
        let centered = |s: &str, x: f32| x + (TEXT_WIDTH - width(s)) / 2.0;

        let label = tr("book.editTitle", "Enter Book Title:");
        text(elements, label, centered(label, lx), 30.0, BLACK);
        // The title box.
        let (bx, by) = to_px(lx, 44.0);
        elements.push(MenuElement::Rect {
            x: bx - gs,
            y: by - gs,
            w: (TEXT_WIDTH + 2.0) * gs,
            h: 16.0 * gs,
            corner_radius: 0.0,
            color: common::rgb(0x6b4a2a),
        });
        elements.push(MenuElement::Rect {
            x: bx,
            y: by,
            w: TEXT_WIDTH * gs,
            h: 14.0 * gs,
            corner_radius: 0.0,
            color: common::rgb(0xf3e6c4),
        });
        let x0 = centered(&self.title, lx);
        text(elements, &self.title, x0, 48.0, BLACK);
        if caret_visible(self.started) {
            let before = &self.title[..self.title_cursor];
            let (cx, cy) = to_px(x0 + width(before), 48.0);
            elements.push(MenuElement::Rect {
                x: cx,
                y: cy - gs,
                w: gs,
                h: 10.0 * gs,
                corner_radius: 0.0,
                color: BLACK,
            });
        }
        let count = format!("{}/{TITLE_BOX_LENGTH}", self.title.chars().count());
        text(
            elements,
            &count,
            lx + TEXT_WIDTH - width(&count),
            62.0,
            DARK_GRAY,
        );
        let by_author = tr("book.byAuthor", "by %1$s").replace("%1$s", &self.author);
        text(
            elements,
            &by_author,
            centered(&by_author, lx),
            76.0,
            DARK_GRAY,
        );

        // The signed book, as it will read.
        let mut title = TextSpan::new(
            if self.title.is_empty() {
                "Untitled".to_owned()
            } else {
                self.title.clone()
            },
            BLACK,
        );
        title.bold = true;
        let shown = width(&title.text) + title.text.chars().count() as f32;
        let (tx, ty) = to_px(rx + (TEXT_WIDTH - shown) / 2.0, 34.0);
        elements.push(MenuElement::McText {
            x: tx,
            y: ty,
            spans: vec![title],
            scale: fs,
            centered: false,
            shadow: false,
        });
        let author = format!("by {}", self.author);
        text(elements, &author, centered(&author, rx), 46.0, DARK_GRAY);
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
            text(elements, &line, rx, 80.0 + row as f32 * 9.0, BLACK);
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
        assert_eq!(out.lectern_button, Some(102));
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

    fn key(code: winit::keyboard::KeyCode, ctrl: bool, shift: bool) -> TextInputEvent {
        TextInputEvent::Key {
            code,
            mods: crate::ui::text_edit::KeyMods {
                shift,
                ctrl,
                alt: false,
                super_key: false,
            },
        }
    }

    #[test]
    fn the_editor_turns_a_spread_and_drops_empty_trailing_pages() {
        let mut edit = BookEdit::new(0, vec!["one".into()], "me".into());
        assert!(edit.turn(true, &width));
        assert_eq!(edit.page_count(), 3);
        assert_eq!(edit.page, 2);
        let typed = [TextInputEvent::Char('x')];
        edit.handle_text_input(&typed, &width);
        assert_eq!(edit.trimmed_pages(), vec!["one", "", "x"]);
        assert!(edit.turn(false, &width));
        assert_eq!(edit.page, 0);
        assert!(!edit.turn(false, &width));
    }

    #[test]
    fn selecting_and_formatting_keeps_the_codes_in_the_page() {
        use winit::keyboard::KeyCode;
        let mut edit = BookEdit::new(0, vec!["hello world".into()], "me".into());
        // The caret is at the end: shift+Ctrl+Left selects the last word.
        edit.handle_text_input(&[key(KeyCode::ArrowLeft, true, true)], &width);
        assert_eq!(edit.field.selection(), (6, 11));
        edit.handle_text_input(&[key(KeyCode::KeyB, true, false)], &width);
        assert_eq!(edit.pages[0], "hello \u{a7}lworld");
        assert_eq!(edit.field.value(), "hello \u{a7}lworld");
        // The selection is still the word, in the new text.
        let (from, to) = edit.field.selection();
        assert_eq!(&edit.field.value()[from..to], "world");
        edit.format_selection(Format::Color('c'), &width);
        assert_eq!(book_format::strip(&edit.pages[0]), "hello world");
        assert!(edit.pages[0].contains("\u{a7}c"));
        // Undo takes both formats back off.
        edit.handle_text_input(&[key(KeyCode::KeyZ, true, false)], &width);
        edit.handle_text_input(&[key(KeyCode::KeyZ, true, false)], &width);
        assert_eq!(edit.pages[0], "hello world");
    }

    #[test]
    fn a_format_that_does_not_fit_is_refused() {
        use winit::keyboard::KeyCode;
        // Every character has no width, so the page holds all 1024.
        let width = |_: &str| 0.0;
        let long = "x".repeat(PAGE_LENGTH);
        let mut edit = BookEdit::new(0, vec![long.clone()], "me".into());
        edit.load_page(&width);
        edit.handle_text_input(&[key(KeyCode::KeyA, true, false)], &width);
        edit.handle_text_input(&[key(KeyCode::KeyB, true, false)], &width);
        assert_eq!(edit.pages[0], long);
        assert!(edit.note.is_some());
    }

    #[test]
    fn backspacing_into_a_code_removes_it_whole() {
        use winit::keyboard::KeyCode;
        let mut edit = BookEdit::new(0, vec!["a\u{a7}lb".into()], "me".into());
        // The caret is after `b`; two backspaces leave `a` and a code with
        // nothing after it, which is tidied away.
        edit.handle_text_input(&[key(KeyCode::Backspace, false, false)], &width);
        edit.handle_text_input(&[key(KeyCode::Backspace, false, false)], &width);
        assert!(!edit.pages[0].contains('\u{a7}') || edit.pages[0].ends_with("\u{a7}l"));
        edit.handle_text_input(&[key(KeyCode::Backspace, false, false)], &width);
        assert_eq!(book_format::strip(&edit.pages[0]), "");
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
