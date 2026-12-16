//! Eternal: the tooltip over a lectern's book or a chiseled bookshelf's
//! slot at the crosshair (`ui::book_tooltip`), and the lectern book the
//! client learns from the lectern's screen.

use eternal_client_core::ui::{book_tooltip, common};
use eternal_game::player::interaction::HitResult;
use eternal_game::world::block_entity_client::ClientState;
use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, TooltipLine};

use super::in_game::GameState;

impl GameState {
    /// The lectern menu's book (`LecternScreen.bookChanged`), kept on the
    /// lectern the crosshair was on when it opened, for the tooltip and the
    /// book's dye.
    pub fn remember_lectern_book(&mut self, item: &pomme_item::ItemStack) {
        let Some(HitResult::Block(hit)) = self.interaction.target else {
            return;
        };
        let book = item.as_present().cloned().map(Box::new);
        if let Some(entity) = self.chunk_store.block_entities.get_mut(&hit.block_pos)
            && matches!(entity.client, ClientState::Lectern(_))
        {
            entity.client = ClientState::Lectern(book);
        }
    }
}

/// Pushes the tooltip of the book at the crosshair, if there is one.
pub fn build(
    game: &GameState,
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
) {
    let Some(HitResult::Block(hit)) = game.interaction.target else {
        return;
    };
    let pos = hit.block_pos;
    let state = game
        .block_registry
        .block_state_data(game.chunk_store.get_block_state(pos.x, pos.y, pos.z));
    if !matches!(state.id(), "lectern" | "chiseled_bookshelf") {
        return;
    }
    let relative = hit.hit_point - pos.corner();
    let cursor = (screen_w / 2.0 + 6.0 * gs, screen_h / 2.0 + 6.0 * gs);
    let hit_face = hit.face;
    let known = game
        .chunk_store
        .block_entities
        .get(&pos)
        .and_then(|entity| {
            book_tooltip::hovered_book(entity, state.properties(), hit_face, relative)
        });
    match known {
        Some(stack) if book_tooltip::written_book_lines(stack).is_some() => {
            let (title, author) = book_tooltip::written_book_lines(stack).unwrap_or_default();
            common::push_tooltip_lines(
                elements,
                cursor,
                screen_w,
                screen_h,
                gs,
                vec![
                    TooltipLine::new(title, common::WHITE),
                    TooltipLine::new(author, common::LIGHT_GRAY),
                ],
            );
        }
        Some(stack) => common::push_stack_tooltip(
            elements,
            stack,
            &game.registries,
            false,
            cursor,
            screen_w,
            screen_h,
            gs,
        ),
        None => {
            // Vanilla servers send a shelf's slots as block state only, so
            // the state says a slot is occupied but no item came with it.
            if book_tooltip::occupied_unknown(state.properties(), hit_face, relative).is_some() {
                common::push_tooltip_lines(
                    elements,
                    cursor,
                    screen_w,
                    screen_h,
                    gs,
                    vec![TooltipLine::new("Book".into(), common::WHITE)],
                );
            }
        }
    }
}
