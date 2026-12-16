//! Eternal: the book screens in the game: a written book opened by the
//! server, a book and quill in hand, and a lectern's book.

use eternal_client_core::ui::book::{BookEdit, BookView, pages_of};
use eternal_client_core::ui::common;
use eternal_game::net::sender::PacketSender;
use eternal_net_client::net::connection::ConnectionHandle;
use eternal_render::renderer::pipelines::menu_overlay::MenuElement;
use pomme_item::ItemStack;
use pomme_item::components::WritableBookContent;
use pomme_protocol::serverbound::{GamePacket, InteractionHand};
use winit::keyboard::KeyCode;

use crate::app::core::AppCore;
use crate::app::phases::Gfx;
use crate::app::phases::in_game::{GameState, handle_chat_ui_action, handle_unattended_command};

/// The lectern menu's page, and its button ids (`LecternMenu`).
pub struct Lectern {
    pub id: i32,
    pub view: BookView,
    /// `LecternMenu.getPage`, from the menu's data.
    pub page: i32,
}

/// The book screen that is up.
pub enum BookScreen {
    /// `BookViewScreen` on a written book in hand.
    View(BookView),
    /// `BookEditScreen`.
    Edit(BookEdit),
    /// `LecternScreen`.
    Lectern(Lectern),
}

impl BookScreen {
    /// The lectern menu this screen is, if it is one.
    pub fn lectern_id(&self) -> Option<i32> {
        match self {
            Self::Lectern(lectern) => Some(lectern.id),
            _ => None,
        }
    }

    /// The page counter, which the harness reports as the menu's title.
    #[cfg(feature = "test-harness")]
    pub fn harness_counter(&self) -> String {
        match self {
            Self::View(view) => view.counter(),
            Self::Edit(edit) => edit.counter(),
            Self::Lectern(lectern) => lectern.view.counter(),
        }
    }

    /// Eternal: a text box (the editor, or a view's search) has the keyboard.
    pub fn wants_text(&self) -> bool {
        match self {
            Self::Edit(_) => true,
            Self::View(view) => view.searching(),
            Self::Lectern(lectern) => lectern.view.searching(),
        }
    }

    /// Eternal: Escape closes an import list or the signing pane before the
    /// screen. Whether it did.
    pub fn escape(&mut self) -> bool {
        match self {
            Self::Edit(edit) => edit.escape(),
            Self::View(view) => view.escape(),
            Self::Lectern(lectern) => lectern.view.escape(),
        }
    }

    /// The harness's name for the screen.
    #[cfg(feature = "test-harness")]
    pub fn harness_name(&self) -> &'static str {
        match self {
            Self::View(_) => "book",
            Self::Edit(edit) if edit.is_signing() => "book_sign",
            Self::Edit(_) => "book_edit",
            Self::Lectern(_) => "lectern",
        }
    }
}

impl GameState {
    /// The stack in `hand`, the main hand's being the selected hotbar slot.
    fn hand_stack(&self, hand: InteractionHand, selected: u8) -> ItemStack {
        match hand {
            InteractionHand::MainHand => self
                .player
                .inventory
                .hotbar_slots()
                .get(selected as usize)
                .cloned()
                .unwrap_or_default(),
            InteractionHand::OffHand => self.player.inventory.offhand().clone(),
        }
    }

    /// `ClientPacketListener.handleOpenBook`: the written book held in
    /// `hand`, if it is one.
    pub fn open_held_book(&mut self, hand: InteractionHand, selected: u8) {
        if let Some(pages) = pages_of(&self.hand_stack(hand, selected)) {
            self.book_screen = Some(BookScreen::View(BookView::new(pages, false)));
        }
    }

    /// `LocalPlayer.openItemGui`: the editor for the book and quill in
    /// `hand`.
    pub fn open_book_editor(&mut self, hand: InteractionHand, selected: u8, author: String) {
        let stack = self.hand_stack(hand, selected);
        let Some(content) = stack
            .as_present()
            .and_then(|stack| stack.component::<WritableBookContent>())
        else {
            return;
        };
        let slot = match hand {
            InteractionHand::MainHand => i32::from(selected),
            InteractionHand::OffHand => 40,
        };
        self.book_screen = Some(BookScreen::Edit(BookEdit::new(
            slot,
            content.page_texts(false),
            author,
        )));
    }

    /// `MenuType.LECTERN` opening: the screen shows what the menu's slot
    /// holds, which the server sends next.
    pub fn open_lectern(&mut self, id: i32) {
        self.book_screen = Some(BookScreen::Lectern(Lectern {
            id,
            view: BookView::new(Vec::new(), true),
            page: 0,
        }));
    }

    /// `LecternScreen.bookChanged`.
    pub fn set_lectern_book(&mut self, item: &ItemStack) {
        // Eternal: the tooltip and dye know the book from here on.
        self.remember_lectern_book(item);
        if let Some(BookScreen::Lectern(lectern)) = &mut self.book_screen {
            lectern.view.set_pages(pages_of(item).unwrap_or_default());
        }
    }

    /// `LecternScreen.pageChanged`: the menu's data slot 0.
    pub fn set_lectern_page(&mut self, page: i32) {
        if let Some(BookScreen::Lectern(lectern)) = &mut self.book_screen {
            lectern.page = page;
        }
    }

    /// Eternal: Escape on a book screen; whether a part of it took it.
    pub fn book_escape(&mut self) -> bool {
        self.book_screen.as_mut().is_some_and(BookScreen::escape)
    }

    /// `Screen.onClose` for a book screen. A lectern's close reaches the
    /// server as the menu closing (`open_menu_id` no longer names it).
    pub fn close_book_screen(&mut self) {
        self.book_screen = None;
    }

    /// `BookEditScreen.saveChanges` after `updateLocalCopy`: the book in the
    /// hand now holds the pages.
    fn update_local_book(&mut self, slot: i32, pages: &[String]) {
        let index = if slot == 40 { 45 } else { 36 + slot as usize };
        let book = self.player.inventory.slot(index).clone();
        if book.is_present() {
            let book = book.with(&WritableBookContent::of_pages(pages.iter().cloned()));
            self.player.inventory.set_slot(index, book);
        }
    }
}

/// Draws the open book screen, if any, and carries out what it asks.
#[allow(clippy::too_many_arguments)]
pub fn build_book_screen(
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    core: &mut AppCore,
    gfx: &Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    text_events: &[eternal_client_core::ui::text_edit::TextInputEvent],
) {
    // `LocalPlayer.openItemGui`, from this frame's use of a book and quill.
    if let Some(hand) = game.interaction.pending_book_edit.take() {
        game.open_book_editor(hand, core.input.selected_slot(), core.user.username.clone());
        core.apply_cursor_grab(&gfx.window, Some(game));
    }
    if game.book_screen.is_none() {
        return;
    }
    // A confirm screen (a link's) sits over the book and takes the input.
    if game.dialog_open() {
        return;
    }
    let cursor = core.input.cursor_pos();
    let clicked = core.input.left_just_pressed();
    let width0 = |spans: &[eternal_text::text_span::TextSpan]| {
        gfx.renderer.menu_spans_width(spans, common::FONT_SIZE)
    };
    let width = |s: &str| gfx.renderer.menu_text_width(s, common::FONT_SIZE).ceil();
    let may_build = !matches!(game.player.game_mode, 2 | 3);
    let key_turn = {
        let input = &core.input;
        i32::from(
            input.key_just_pressed(KeyCode::ArrowRight)
                || input.key_just_pressed(KeyCode::PageDown),
        ) - i32::from(
            input.key_just_pressed(KeyCode::ArrowLeft) || input.key_just_pressed(KeyCode::PageUp),
        )
    };
    // Eternal: Ctrl+F opens a viewer's search, Home and End go to the ends,
    // and typing goes to the search box.
    {
        let find = core.input.ctrl_held() && core.input.key_just_pressed(KeyCode::KeyF);
        let first = core.input.key_just_pressed(KeyCode::Home);
        let last = core.input.key_just_pressed(KeyCode::End);
        let view = match game.book_screen.as_mut() {
            Some(BookScreen::View(view)) => Some(view),
            Some(BookScreen::Lectern(lectern)) => Some(&mut lectern.view),
            _ => None,
        };
        if let Some(view) = view {
            if find {
                view.toggle_search();
            } else if !view.searching() {
                if first {
                    view.jump(true);
                } else if last {
                    view.jump(false);
                }
            }
            view.handle_search_input(text_events);
        }
    }
    let advanced = core.menu.advanced_item_tooltips;
    let mut close = false;
    let mut command = None;
    let mut url = None;
    let mut turned = false;
    let mut save = None;
    let mut lectern_button = None;
    match game.book_screen.as_mut().expect("checked") {
        BookScreen::View(view) => {
            view.set_dir(&core.data_dirs.game_dir);
            let out = view.build(
                elements,
                sw,
                sh,
                gs,
                cursor,
                clicked,
                key_turn,
                None,
                false,
                advanced,
                &core.input.key_bindings,
                &width0,
            );
            (close, command, url, turned) = (out.close, out.command, out.url, out.turned);
        }
        BookScreen::Lectern(lectern) => {
            lectern.view.set_dir(&core.data_dirs.game_dir);
            let out = lectern.view.build(
                elements,
                sw,
                sh,
                gs,
                cursor,
                clicked,
                key_turn,
                Some(lectern.page),
                may_build,
                advanced,
                &core.input.key_bindings,
                &width0,
            );
            lectern_button = out.lectern_button.map(|button| (lectern.id, button));
            (close, command, url) = (out.close, out.command, out.url);
        }
        BookScreen::Edit(edit) => {
            edit.set_context(&core.data_dirs.game_dir, core.input.left_held());
            let typed = edit.handle_text_input(text_events, &width);
            let out = edit.build(elements, sw, sh, gs, cursor, clicked, &width);
            turned = out.turned;
            save = typed
                .or(out.save)
                .map(|(pages, title)| (edit.slot, pages, title));
        }
    }
    if turned {
        core.audio.play_ui_sound("item.book.page_turn", 1.0, 1.0);
    }
    if let Some((container_id, button_id)) = lectern_button {
        connection.packet_tx.send(GamePacket::ContainerButtonClick {
            container_id,
            button_id,
        });
    }
    if let Some((slot, pages, title)) = save {
        send_edit(&connection.packet_tx, slot, pages.clone(), title.clone());
        if title.is_none() {
            game.update_local_book(slot, &pages);
        }
        close = true;
    }
    if let Some(command) = command {
        handle_unattended_command(&command, connection, game);
    }
    if let Some(url) = url
        && let Some(action) = game.chat.request_open_url(url)
    {
        handle_chat_ui_action(action, core, connection, game);
    }
    if close {
        game.close_book_screen();
        core.apply_cursor_grab(&gfx.window, Some(game));
    }
    core.input.clear_just_pressed_actions();
}

/// `ServerboundEditBookPacket`, with its limits: at most 100 pages of 1024
/// characters, a title of at most 32.
fn send_edit(packet_tx: &PacketSender, slot: i32, pages: Vec<String>, title: Option<String>) {
    packet_tx.send(GamePacket::EditBook {
        slot,
        pages: pages
            .into_iter()
            .take(100)
            .map(|page| page.chars().take(1024).collect())
            .collect(),
        title: title.map(|title| title.chars().take(32).collect()),
    });
}
