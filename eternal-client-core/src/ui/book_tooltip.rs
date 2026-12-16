//! Eternal: what the crosshair shows over a lectern's book or a chiseled
//! bookshelf's slot, and the dye of a lectern's book. What the client knows:
//! a chiseled bookshelf's six slots come in its block entity data; a
//! lectern's book is not sent to the client by vanilla servers, so the book
//! is known once the lectern's screen has shown it (or if a server sends it).

use eternal_game::world::block_entity::StoredBlockEntity;
use eternal_game::world::block_entity_client::ClientState;
use eternal_world::block::PropMap;
use eternal_world::block::direction::Direction;
use pomme_item::ItemStackData;
use pomme_item::components::{DyedColor, WrittenBookContent};

/// `ChiseledBookShelfBlock.getHitSlot`: the slot of a shelf facing `facing`
/// that a hit on `face` at `hit` (relative to the block) lands in.
pub fn shelf_slot(facing: &str, face: Direction, hit: glam::DVec3) -> Option<usize> {
    let name = match face {
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
        _ => return None,
    };
    if name != facing {
        return None;
    }
    // `getRelativeHitCoordinatesForBlockFace`.
    let (x, y) = match face {
        Direction::North => (1.0 - hit.x, hit.y),
        Direction::South => (hit.x, hit.y),
        Direction::West => (hit.z, hit.y),
        _ => (1.0 - hit.z, hit.y),
    };
    let row = if y >= 0.5 { 0 } else { 1 };
    let column = if x < 0.375 {
        0
    } else if x < 0.6875 {
        1
    } else {
        2
    };
    Some(column + row * 3)
}

/// The book `entity` (a lectern or chiseled bookshelf with block state
/// `props`) shows for a hit on `face` at `hit` (relative to its block).
pub fn hovered_book<'a>(
    entity: &'a StoredBlockEntity,
    props: &PropMap,
    face: Direction,
    hit: glam::DVec3,
) -> Option<&'a ItemStackData> {
    match &entity.client {
        ClientState::Lectern(book) if props.get("has_book") == Some("true") => book.as_deref(),
        ClientState::Shelf(slots) => {
            let slot = shelf_slot(props.get("facing")?, face, hit)?;
            slots[slot].as_ref()
        }
        _ => None,
    }
}

/// Whether a chiseled bookshelf slot looked at holds a book the block state
/// marks as occupied, though the client has no item for it.
pub fn occupied_unknown(props: &PropMap, face: Direction, hit: glam::DVec3) -> Option<usize> {
    let slot = shelf_slot(props.get("facing")?, face, hit)?;
    let key = [
        "slot_0_occupied",
        "slot_1_occupied",
        "slot_2_occupied",
        "slot_3_occupied",
        "slot_4_occupied",
        "slot_5_occupied",
    ][slot];
    (props.get(key) == Some("true")).then_some(slot)
}

/// A written book's title and `by author` lines, which the item tooltip
/// leaves to the book's own name; `None` for any other stack.
pub fn written_book_lines(stack: &ItemStackData) -> Option<(String, String)> {
    let book = stack.component::<WrittenBookContent>()?;
    Some((book.title.get(false).clone(), format!("by {}", book.author)))
}

/// A lectern's book tint: its `dyed_color`, as the item draws it.
pub fn lectern_tint(entity: &StoredBlockEntity) -> [f32; 4] {
    let ClientState::Lectern(Some(book)) = &entity.client else {
        return [1.0; 4];
    };
    book.component::<DyedColor>().map_or([1.0; 4], |dyed| {
        let rgb = dyed.rgb as u32;
        [
            ((rgb >> 16) & 0xff) as f32 / 255.0,
            ((rgb >> 8) & 0xff) as f32 / 255.0,
            (rgb & 0xff) as f32 / 255.0,
            1.0,
        ]
    })
}

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::*;

    #[test]
    fn a_shelf_front_is_two_rows_of_three() {
        // South-facing: x runs left to right as seen from the front.
        let at = |x, y| shelf_slot("south", Direction::South, DVec3::new(x, y, 1.0));
        assert_eq!(at(0.1, 0.9), Some(0));
        assert_eq!(at(0.5, 0.9), Some(1));
        assert_eq!(at(0.9, 0.9), Some(2));
        assert_eq!(at(0.1, 0.1), Some(3));
        assert_eq!(at(0.9, 0.1), Some(5));
    }

    #[test]
    fn other_faces_and_sides_are_no_slot() {
        let hit = DVec3::new(0.5, 0.5, 0.5);
        assert_eq!(shelf_slot("south", Direction::North, hit), None);
        assert_eq!(shelf_slot("south", Direction::Up, hit), None);
    }

    #[test]
    fn the_columns_mirror_on_a_north_front() {
        let at = |x| shelf_slot("north", Direction::North, DVec3::new(x, 0.9, 0.0));
        assert_eq!(at(0.9), Some(0));
        assert_eq!(at(0.1), Some(2));
    }
}
