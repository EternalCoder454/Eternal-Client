//! Eternal: connected glass made from whatever glass texture is loaded. Each
//! of the 47 cases is the texture with the frame taken off the sides that
//! join a neighbour: those border texels take the interior texels just
//! inside them, so the frame only runs around the outside of a connected
//! pane. A corner whose two edges join but whose diagonal doesn't keeps its
//! frame corner.

use super::layout::{CASES, DOWN, DOWN_LEFT, DOWN_RIGHT, LEFT, RIGHT, UP, UP_LEFT, UP_RIGHT};

/// The frame's width in texels: one texel at 16x, scaled with the texture.
pub fn border_width(width: u32, height: u32) -> u32 {
    (width.min(height) / 16).max(1)
}

/// The texture `rgba` (`width` x `height`) for 47-tile case `case`.
pub fn connected_tile(rgba: &[u8], width: u32, height: u32, case: u8) -> Vec<u8> {
    let mut out = rgba.to_vec();
    let b = border_width(width, height);
    if width <= 2 * b || height <= 2 * b {
        return out;
    }
    let (w, h) = (width as usize, height as usize);
    let b = b as usize;
    let index = |x: usize, y: usize| (y * w + x) * 4;
    let copy = |out: &mut Vec<u8>, to: (usize, usize), from: (usize, usize)| {
        let (t, f) = (index(to.0, to.1), index(from.0, from.1));
        out.copy_within(f..f + 4, t);
    };
    // Columns first, then rows, each reading the texture as it stands, so a
    // corner where two joined edges meet ends up interior.
    for x in 0..b {
        for y in 0..h {
            if case & LEFT != 0 {
                copy(&mut out, (x, y), (b, y));
            }
            if case & RIGHT != 0 {
                copy(&mut out, (w - 1 - x, y), (w - 1 - b, y));
            }
        }
    }
    for y in 0..b {
        for x in 0..w {
            if case & UP != 0 {
                copy(&mut out, (x, y), (x, b));
            }
            if case & DOWN != 0 {
                copy(&mut out, (x, h - 1 - y), (x, h - 1 - b));
            }
        }
    }
    // Cut-in corners: both edges join but the diagonal doesn't, so the
    // frame's corner shows there.
    let corners = [
        (UP_LEFT, UP | LEFT, 0, 0),
        (UP_RIGHT, UP | RIGHT, w - b, 0),
        (DOWN_LEFT, DOWN | LEFT, 0, h - b),
        (DOWN_RIGHT, DOWN | RIGHT, w - b, h - b),
    ];
    for (corner, edges, x0, y0) in corners {
        if case & edges == edges && case & corner == 0 {
            for y in y0..y0 + b {
                for x in x0..x0 + b {
                    let i = index(x, y);
                    out[i..i + 4].copy_from_slice(&rgba[i..i + 4]);
                }
            }
        }
    }
    out
}

/// All 47 tiles, by tile index.
pub fn connected_tiles(rgba: &[u8], width: u32, height: u32) -> Vec<Vec<u8>> {
    CASES
        .iter()
        .map(|&case| connected_tile(rgba, width, height, case))
        .collect()
}

/// The glass blocks that connect by default, each with the texture its
/// faces use: `(texture, blocks)`.
pub fn builtin_glass() -> Vec<(String, Vec<String>)> {
    const COLORS: [&str; 16] = [
        "white",
        "orange",
        "magenta",
        "light_blue",
        "yellow",
        "lime",
        "pink",
        "gray",
        "light_gray",
        "cyan",
        "purple",
        "blue",
        "brown",
        "green",
        "red",
        "black",
    ];
    let with_pane = |block: &str| vec![block.to_string(), format!("{block}_pane")];
    let mut out = vec![
        ("glass".to_string(), with_pane("glass")),
        ("tinted_glass".to_string(), vec!["tinted_glass".to_string()]),
    ];
    for color in COLORS {
        let block = format!("{color}_stained_glass");
        out.push((block.clone(), with_pane(&block)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::chunk::ctm::layout::ctm_tile;

    /// A 16x16 glass: an opaque white frame one texel wide around a clear
    /// middle with one opaque grey texel at (5, 5).
    fn glass() -> Vec<u8> {
        let mut rgba = vec![0u8; 16 * 16 * 4];
        for y in 0..16 {
            for x in 0..16 {
                let i = (y * 16 + x) * 4;
                if x == 0 || y == 0 || x == 15 || y == 15 {
                    rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
        }
        let i = (5 * 16 + 5) * 4;
        rgba[i..i + 4].copy_from_slice(&[128, 128, 128, 255]);
        rgba
    }

    fn alpha(rgba: &[u8], x: usize, y: usize) -> u8 {
        rgba[(y * 16 + x) * 4 + 3]
    }

    fn framed(rgba: &[u8]) -> [bool; 4] {
        // Left, right, top, bottom: the middle of each side.
        [
            alpha(rgba, 0, 8) != 0,
            alpha(rgba, 15, 8) != 0,
            alpha(rgba, 8, 0) != 0,
            alpha(rgba, 8, 15) != 0,
        ]
    }

    #[test]
    fn alone_keeps_the_texture() {
        assert_eq!(connected_tile(&glass(), 16, 16, 0), glass());
    }

    #[test]
    fn joined_sides_lose_their_frame() {
        let tiles = connected_tiles(&glass(), 16, 16);
        assert_eq!(tiles.len(), 47);
        for (tile, rgba) in tiles.iter().enumerate() {
            let case = CASES[tile];
            assert_eq!(
                framed(rgba),
                [
                    case & LEFT == 0,
                    case & RIGHT == 0,
                    case & UP == 0,
                    case & DOWN == 0
                ],
                "tile {tile}"
            );
            // The interior never changes.
            for y in 1..15 {
                for x in 1..15 {
                    let i = (y * 16 + x) * 4;
                    assert_eq!(rgba[i..i + 4], glass()[i..i + 4]);
                }
            }
        }
    }

    #[test]
    fn corners_follow_the_diagonals() {
        let all = LEFT | RIGHT | UP | DOWN;
        // Every neighbour joined: no frame anywhere.
        let full = connected_tile(&glass(), 16, 16, CASES[ctm_tile(0xff) as usize]);
        assert!((0..16).all(|i| {
            [(i, 0), (0, i), (15, i), (i, 15)]
                .iter()
                .all(|&(x, y)| alpha(&full, x, y) == 0)
        }));
        // Edges joined, diagonals not: only the four corner texels remain.
        let cut = connected_tile(&glass(), 16, 16, all);
        for (x, y) in [(0, 0), (15, 0), (0, 15), (15, 15)] {
            assert_eq!(alpha(&cut, x, y), 255);
        }
        assert_eq!(alpha(&cut, 1, 0), 0);
        assert_eq!(alpha(&cut, 0, 1), 0);
        // Joined left and up with the diagonal: that corner goes too.
        let joined = connected_tile(&glass(), 16, 16, LEFT | UP | UP_LEFT);
        assert_eq!(alpha(&joined, 0, 0), 0);
        assert_eq!(alpha(&joined, 15, 0), 255);
        assert_eq!(alpha(&joined, 0, 15), 255);
    }

    #[test]
    fn wider_frames_scale_with_resolution() {
        assert_eq!(border_width(16, 16), 1);
        assert_eq!(border_width(32, 32), 2);
        assert_eq!(border_width(8, 8), 1);
        let mut big = vec![0u8; 32 * 32 * 4];
        for y in 0..32 {
            for x in 0..32 {
                if x < 2 || y < 2 || x > 29 || y > 29 {
                    big[(y * 32 + x) * 4 + 3] = 255;
                }
            }
        }
        let tile = connected_tile(&big, 32, 32, LEFT);
        assert_eq!(tile[(16 * 32) * 4 + 3], 0);
        assert_eq!(tile[(16 * 32 + 1) * 4 + 3], 0);
        assert_eq!(tile[(16 * 32 + 31) * 4 + 3], 255);
    }

    #[test]
    fn builtin_glass_covers_every_colour_and_pane() {
        let glass = builtin_glass();
        assert_eq!(glass.len(), 18);
        assert!(
            glass
                .iter()
                .any(|(texture, blocks)| texture == "red_stained_glass"
                    && blocks
                        == &[
                            "red_stained_glass".to_string(),
                            "red_stained_glass_pane".to_string()
                        ])
        );
        assert!(glass.iter().any(
            |(texture, blocks)| texture == "glass" && blocks.iter().any(|b| b == "glass_pane")
        ));
    }
}
