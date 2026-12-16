//! Eternal: panes and iron bars hide the faces they join each other by, as
//! vanilla's `IronBarsBlock.skipRendering` does: stacked panes hide their
//! top and bottom edges, and two panes joined side by side the edges
//! between them.

use eternal_world::block::BlockStateData;
use eternal_world::block::direction::Direction;

/// Whether a pane or bars block's face toward `direction` hides against
/// `neighbour`. Only called with the same block on both sides.
pub fn joined_bars_hide(
    data: &BlockStateData,
    neighbour: &BlockStateData,
    direction: Direction,
) -> bool {
    let id = data.id();
    if !(id.ends_with("_pane") || id == "iron_bars") {
        return false;
    }
    let side = |d: Direction| match d {
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
        Direction::Up | Direction::Down => "",
    };
    match direction {
        Direction::Up | Direction::Down => true,
        d => {
            data.properties().get(side(d)) == Some("true")
                && neighbour.properties().get(side(d.opposite())) == Some("true")
        }
    }
}

#[cfg(test)]
mod tests {
    use eternal_world::block::BlockStateTable;

    use super::*;

    #[test]
    fn panes_hide_the_faces_they_join_by() {
        let t = BlockStateTable::native();
        let pane = |props: &[(&str, &str)]| t.block_state_data(t.find_state("glass_pane", props));
        let east_west = pane(&[
            ("east", "true"),
            ("west", "true"),
            ("north", "false"),
            ("south", "false"),
        ]);
        let alone = pane(&[
            ("east", "false"),
            ("west", "false"),
            ("north", "false"),
            ("south", "false"),
        ]);
        assert!(joined_bars_hide(east_west, east_west, Direction::East));
        assert!(joined_bars_hide(east_west, east_west, Direction::Up));
        assert!(joined_bars_hide(alone, alone, Direction::Down));
        // Not joined toward the neighbour: the face shows.
        assert!(!joined_bars_hide(alone, east_west, Direction::East));
        assert!(!joined_bars_hide(east_west, east_west, Direction::North));
        let glass = t.block_state_data(t.find_state("glass", &[]));
        assert!(!joined_bars_hide(glass, glass, Direction::Up));
    }
}
