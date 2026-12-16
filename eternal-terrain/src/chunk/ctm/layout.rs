//! Eternal: OptiFine's 47-tile connected-texture layout (`method=ctm`), as
//! its documented template lays the tiles out, and the five-tile compact form
//! (`method=ctm_compact`) built up into the same 47 cases.
//!
//! A case is which of a face's eight neighbours (in texture space) it joins.
//! A corner only counts when both edges beside it join too, so 256 raw masks
//! fold into 47 cases.

/// The neighbour joining on the texture's left.
pub const LEFT: u8 = 1;
pub const RIGHT: u8 = 2;
pub const UP: u8 = 4;
pub const DOWN: u8 = 8;
pub const UP_LEFT: u8 = 16;
pub const UP_RIGHT: u8 = 32;
pub const DOWN_LEFT: u8 = 64;
pub const DOWN_RIGHT: u8 = 128;

/// Every corner with the two edges it needs.
const CORNERS: [(u8, u8); 4] = [
    (UP_LEFT, UP | LEFT),
    (UP_RIGHT, UP | RIGHT),
    (DOWN_LEFT, DOWN | LEFT),
    (DOWN_RIGHT, DOWN | RIGHT),
];

/// `mask` with each corner cleared unless both its edges join.
pub const fn normalize(mask: u8) -> u8 {
    let mut out = mask & (LEFT | RIGHT | UP | DOWN);
    let mut i = 0;
    while i < CORNERS.len() {
        let (corner, edges) = CORNERS[i];
        if mask & corner != 0 && mask & edges == edges {
            out |= corner;
        }
        i += 1;
    }
    out
}

/// Every corner `edges` makes possible, joined.
const fn full_corners(edges: u8) -> u8 {
    normalize(edges | UP_LEFT | UP_RIGHT | DOWN_LEFT | DOWN_RIGHT)
}

/// The template's tiles with a corner cut in: `(tile, edges, joined
/// corners)`. Columns 0 to 3 of the template are the sixteen edge cases with
/// every corner joined; columns 4 to 11 are these.
const CUT_CORNERS: [(u8, u8, u8); 31] = [
    // Two edges, the corner between them open.
    (4, RIGHT | DOWN, 0),
    (5, LEFT | DOWN, 0),
    (16, RIGHT | UP, 0),
    (17, LEFT | UP, 0),
    // Three edges.
    (6, RIGHT | UP | DOWN, 0),
    (28, RIGHT | UP | DOWN, DOWN_RIGHT),
    (30, RIGHT | UP | DOWN, UP_RIGHT),
    (7, LEFT | RIGHT | DOWN, 0),
    (29, LEFT | RIGHT | DOWN, DOWN_LEFT),
    (31, LEFT | RIGHT | DOWN, DOWN_RIGHT),
    (18, LEFT | RIGHT | UP, 0),
    (40, LEFT | RIGHT | UP, UP_RIGHT),
    (42, LEFT | RIGHT | UP, UP_LEFT),
    (19, LEFT | UP | DOWN, 0),
    (41, LEFT | UP | DOWN, UP_LEFT),
    (43, LEFT | UP | DOWN, DOWN_LEFT),
    // Four edges.
    (8, ALL_EDGES, UP_RIGHT),
    (9, ALL_EDGES, DOWN_RIGHT),
    (20, ALL_EDGES, UP_LEFT),
    (21, ALL_EDGES, DOWN_LEFT),
    (10, ALL_EDGES, UP_LEFT | DOWN_LEFT),
    (11, ALL_EDGES, UP_LEFT | UP_RIGHT),
    (22, ALL_EDGES, DOWN_LEFT | DOWN_RIGHT),
    (23, ALL_EDGES, UP_RIGHT | DOWN_RIGHT),
    (34, ALL_EDGES, UP_RIGHT | DOWN_LEFT),
    (35, ALL_EDGES, UP_LEFT | DOWN_RIGHT),
    (32, ALL_EDGES, UP_LEFT | UP_RIGHT | DOWN_LEFT),
    (33, ALL_EDGES, UP_LEFT | UP_RIGHT | DOWN_RIGHT),
    (44, ALL_EDGES, UP_LEFT | DOWN_LEFT | DOWN_RIGHT),
    (45, ALL_EDGES, UP_RIGHT | DOWN_LEFT | DOWN_RIGHT),
    (46, ALL_EDGES, 0),
];

const ALL_EDGES: u8 = LEFT | RIGHT | UP | DOWN;

/// Each tile's case, by tile index.
pub const CASES: [u8; 47] = {
    let mut cases = [0u8; 47];
    // Columns: none, right, both, left. Rows: none, down, both, up.
    let columns = [0, RIGHT, LEFT | RIGHT, LEFT];
    let rows = [0, DOWN, UP | DOWN, UP];
    let mut row = 0;
    while row < 4 {
        let mut column = 0;
        while column < 4 {
            let edges = columns[column] | rows[row];
            cases[row * 12 + column] = full_corners(edges);
            column += 1;
        }
        row += 1;
    }
    let mut i = 0;
    while i < CUT_CORNERS.len() {
        let (tile, edges, corners) = CUT_CORNERS[i];
        cases[tile as usize] = edges | corners;
        i += 1;
    }
    cases
};

/// The tile for each raw neighbour mask.
const TILE_OF_MASK: [u8; 256] = {
    let mut table = [0u8; 256];
    let mut mask = 0;
    while mask < 256 {
        let case = normalize(mask as u8);
        let mut tile = 0;
        while tile < 47 {
            if CASES[tile] == case {
                table[mask] = tile as u8;
            }
            tile += 1;
        }
        mask += 1;
    }
    table
};

/// The 47-tile template's tile for a face whose neighbours join as `mask`.
#[inline]
pub fn ctm_tile(mask: u8) -> u8 {
    TILE_OF_MASK[mask as usize]
}

/// `method=horizontal`'s tile: left end, middle, right end, alone.
pub fn horizontal_tile(left: bool, right: bool) -> u8 {
    match (left, right) {
        (false, true) => 0,
        (true, true) => 1,
        (true, false) => 2,
        (false, false) => 3,
    }
}

/// `method=vertical`'s tile: top end, middle, bottom end, alone.
pub fn vertical_tile(up: bool, down: bool) -> u8 {
    match (up, down) {
        (false, true) => 0,
        (true, true) => 1,
        (true, false) => 2,
        (false, false) => 3,
    }
}

/// `method=horizontal+vertical`: the horizontal tiles, and for a face alone
/// sideways the vertical ones at 4 to 6.
pub fn horizontal_vertical_tile(left: bool, right: bool, up: bool, down: bool) -> u8 {
    match horizontal_tile(left, right) {
        3 => match vertical_tile(up, down) {
            3 => 3,
            tile => tile + 4,
        },
        tile => tile,
    }
}

/// `method=vertical+horizontal`: the vertical tiles, and for a face alone
/// up and down the horizontal ones at 4 to 6.
pub fn vertical_horizontal_tile(left: bool, right: bool, up: bool, down: bool) -> u8 {
    match vertical_tile(up, down) {
        3 => match horizontal_tile(left, right) {
            3 => 3,
            tile => tile + 4,
        },
        tile => tile,
    }
}

/// The compact tiles: no joins, all joins, joined sideways (borders top and
/// bottom), joined up and down (borders left and right), and every edge
/// joined with the corners cut in.
pub const COMPACT_NONE: usize = 0;
pub const COMPACT_ALL: usize = 1;
pub const COMPACT_HORIZONTAL: usize = 2;
pub const COMPACT_VERTICAL: usize = 3;
pub const COMPACT_CORNERS: usize = 4;

/// Which compact tile each quarter of `case` takes, as `[up-left, up-right,
/// down-left, down-right]`.
pub fn compact_quarters(case: u8) -> [usize; 4] {
    let quarter =
        |side: u8, vertical: u8, corner: u8| match (case & side != 0, case & vertical != 0) {
            (false, false) => COMPACT_NONE,
            (true, false) => COMPACT_HORIZONTAL,
            (false, true) => COMPACT_VERTICAL,
            (true, true) if case & corner != 0 => COMPACT_ALL,
            (true, true) => COMPACT_CORNERS,
        };
    [
        quarter(LEFT, UP, UP_LEFT),
        quarter(RIGHT, UP, UP_RIGHT),
        quarter(LEFT, DOWN, DOWN_LEFT),
        quarter(RIGHT, DOWN, DOWN_RIGHT),
    ]
}

/// Builds the 47-tile case `case` from five same-sized compact tiles: each
/// quarter of the face copied from the tile [`compact_quarters`] picks.
pub fn compose_compact(tiles: [&[u8]; 5], width: u32, height: u32, case: u8) -> Vec<u8> {
    let quarters = compact_quarters(case);
    let (half_w, half_h) = (width / 2, height / 2);
    let mut out = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let quarter = usize::from(y >= half_h) * 2 + usize::from(x >= half_w);
            let i = ((y * width + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(&tiles[quarters[quarter]][i..i + 4]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(left: bool, right: bool, up: bool, down: bool, corners: u8) -> u8 {
        let mut mask = corners;
        for (on, bit) in [(left, LEFT), (right, RIGHT), (up, UP), (down, DOWN)] {
            if on {
                mask |= bit;
            }
        }
        ctm_tile(mask)
    }

    #[test]
    fn every_case_has_its_own_tile() {
        let mut seen = [false; 47];
        for &case in &CASES {
            assert_eq!(normalize(case), case, "case {case:#010b} isn't normal");
        }
        for (tile, &case) in CASES.iter().enumerate() {
            assert_eq!(ctm_tile(case) as usize, tile);
            assert!(!seen[tile]);
            seen[tile] = true;
        }
        // 47 distinct cases: the 16 edge sets and their cut corners.
        let mut distinct: Vec<u8> = (0..=255u8).map(normalize).collect();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(distinct.len(), 47);
    }

    #[test]
    fn every_mask_maps_to_the_tile_of_its_case() {
        for mask in 0..=255u8 {
            let tile = ctm_tile(mask);
            assert!(tile < 47);
            assert_eq!(CASES[tile as usize], normalize(mask), "mask {mask:#010b}");
        }
    }

    #[test]
    fn the_edge_tiles_follow_the_template_grid() {
        let all = UP_LEFT | UP_RIGHT | DOWN_LEFT | DOWN_RIGHT;
        assert_eq!(tile(false, false, false, false, 0), 0);
        assert_eq!(tile(false, true, false, false, 0), 1);
        assert_eq!(tile(true, true, false, false, 0), 2);
        assert_eq!(tile(true, false, false, false, 0), 3);
        assert_eq!(tile(false, false, false, true, 0), 12);
        assert_eq!(tile(false, true, false, true, all), 13);
        assert_eq!(tile(true, true, true, true, all), 26);
        assert_eq!(tile(false, false, true, false, 0), 36);
        assert_eq!(tile(true, false, true, false, all), 39);
        // Corners that can't show are ignored.
        assert_eq!(tile(false, false, false, false, all), 0);
        assert_eq!(tile(true, true, false, false, all), 2);
    }

    #[test]
    fn cut_corners_take_their_tiles() {
        assert_eq!(tile(false, true, false, true, 0), 4);
        assert_eq!(tile(true, false, false, true, 0), 5);
        assert_eq!(tile(true, true, true, true, 0), 46);
        assert_eq!(
            tile(true, true, true, true, UP_RIGHT | DOWN_LEFT | DOWN_RIGHT),
            45
        );
        assert_eq!(tile(true, true, true, true, UP_RIGHT), 8);
        assert_eq!(tile(false, true, true, true, DOWN_RIGHT), 28);
        assert_eq!(tile(true, false, true, true, DOWN_LEFT), 43);
    }

    #[test]
    fn line_methods() {
        assert_eq!(horizontal_tile(false, false), 3);
        assert_eq!(horizontal_tile(false, true), 0);
        assert_eq!(vertical_tile(true, false), 2);
        assert_eq!(horizontal_vertical_tile(true, true, true, true), 1);
        assert_eq!(horizontal_vertical_tile(false, false, false, true), 4);
        assert_eq!(horizontal_vertical_tile(false, false, false, false), 3);
        assert_eq!(vertical_horizontal_tile(true, false, false, false), 6);
        assert_eq!(vertical_horizontal_tile(true, false, true, true), 1);
    }

    #[test]
    fn compact_quarters_pick_by_edge() {
        assert_eq!(compact_quarters(0), [COMPACT_NONE; 4]);
        assert_eq!(compact_quarters(CASES[26]), [COMPACT_ALL; 4]);
        assert_eq!(compact_quarters(CASES[46]), [COMPACT_CORNERS; 4]);
        assert_eq!(compact_quarters(CASES[2]), [COMPACT_HORIZONTAL; 4]);
        assert_eq!(compact_quarters(CASES[24]), [COMPACT_VERTICAL; 4]);
        // Tile 1 joins only on the right.
        assert_eq!(
            compact_quarters(CASES[1]),
            [
                COMPACT_NONE,
                COMPACT_HORIZONTAL,
                COMPACT_NONE,
                COMPACT_HORIZONTAL
            ]
        );
    }

    #[test]
    fn compose_takes_each_quarter_from_its_tile() {
        let tiles: Vec<Vec<u8>> = (0..5u8).map(|t| vec![t; 4 * 4 * 4]).collect();
        let refs = [&tiles[0][..], &tiles[1], &tiles[2], &tiles[3], &tiles[4]];
        let out = compose_compact(refs, 4, 4, CASES[1]);
        let at = |x: usize, y: usize| out[(y * 4 + x) * 4];
        assert_eq!(at(0, 0), COMPACT_NONE as u8);
        assert_eq!(at(3, 0), COMPACT_HORIZONTAL as u8);
        assert_eq!(at(1, 3), COMPACT_NONE as u8);
        assert_eq!(at(2, 3), COMPACT_HORIZONTAL as u8);
    }
}
