//! Eternal: OptiFine's overlay methods (`overlay`, `overlay_ctm`,
//! `overlay_random`, `overlay_repeat`, `overlay_fixed`), which draw a tile
//! over a face wherever a neighbour in the face's plane matches
//! `connectTiles` or `connectBlocks` (grass edges on dirt, ore borders), and
//! the emissive sprite drawn over a face, plus the biome names that
//! `biomes=` limits are read against.

use std::sync::RwLock;

use eternal_bake::model::{Direction, TextureId};
use eternal_bake::render_assets::Tint;
use pomme_block::BlockState;

use super::properties::Method;
use super::{BlockCtm, Frame, Rule, Tile, add, dot, layout, neg, pick_random};
use crate::chunk::atlas::AtlasRegion;

/// How an overlay is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayTint {
    None,
    /// The quad's own tint (`tintIndex` with no `tintBlock`).
    Quad,
    /// The tint a block gives (`tintBlock`).
    Of(Tint),
}

impl OverlayTint {
    pub fn from_properties(tint_index: i32, tint_block: Option<&str>) -> Self {
        if tint_index < 0 && tint_block.is_none() {
            return Self::None;
        }
        match tint_block.and_then(tint_of_block) {
            Some(tint) => Self::Of(tint),
            None if tint_block.is_some() => Self::None,
            None => Self::Quad,
        }
    }
}

/// The tint a block's faces take.
fn tint_of_block(block: &str) -> Option<Tint> {
    let name = block.rsplit(':').next().unwrap_or(block);
    Some(match name {
        "grass_block" | "short_grass" | "tall_grass" | "fern" | "large_fern" | "sugar_cane"
        | "grass" | "podzol_grass" => Tint::Grass,
        "water" | "bubble_column" | "water_cauldron" => Tint::Water,
        "birch_leaves" | "spruce_leaves" => return None,
        n if n.ends_with("_leaves") || n == "vine" => Tint::Foliage,
        _ => return None,
    })
}

/// One overlay quad over a face.
#[derive(Clone, Copy, Debug)]
pub struct Overlay {
    pub region: AtlasRegion,
    pub tint: OverlayTint,
    pub translucent: bool,
}

/// At most this many overlay rules draw on one face.
const MAX_OVERLAYS: usize = 4;

static BIOME_NAMES: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// The biome registry's names in id order, for `biomes=` limits.
pub fn set_biome_names(names: impl Iterator<Item = String>) {
    let names: Vec<String> = names
        .map(|n| {
            n.strip_prefix("minecraft:")
                .unwrap_or(&n)
                .to_ascii_lowercase()
        })
        .collect();
    *BIOME_NAMES
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = names;
}

/// Whether biome `id` is one of `list`.
pub fn biome_in(list: &[Box<str>], id: u32) -> bool {
    let names = BIOME_NAMES
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    names
        .get(id as usize)
        .is_some_and(|name| list.iter().any(|b| **b == **name))
}

/// The 17-tile overlay layout (`method=overlay`), read off OptiFine's
/// published template (`overlay.webp`): which neighbour edges each tile's
/// border runs along. Tile 8 has all four; the left/right and top/bottom
/// pairs have no tile of their own and take two.
const OVERLAY_EDGE_TILES: [(u8, usize); 13] = [
    (layout::DOWN, 1),
    (layout::RIGHT | layout::DOWN, 3),
    (layout::LEFT | layout::DOWN, 4),
    (layout::LEFT | layout::RIGHT | layout::DOWN, 5),
    (layout::LEFT | layout::UP | layout::DOWN, 6),
    (layout::RIGHT, 7),
    (layout::LEFT | layout::RIGHT | layout::UP | layout::DOWN, 8),
    (layout::LEFT, 9),
    (layout::RIGHT | layout::UP, 10),
    (layout::LEFT | layout::UP, 11),
    (layout::RIGHT | layout::UP | layout::DOWN, 12),
    (layout::LEFT | layout::RIGHT | layout::UP, 13),
    (layout::UP, 15),
];

/// Tiles 0, 2, 14 and 16: a lone corner, for a diagonal neighbour that no
/// edge neighbour already covers.
const OVERLAY_CORNER_TILES: [(u8, usize); 4] = [
    (layout::DOWN_RIGHT, 0),
    (layout::DOWN_LEFT, 2),
    (layout::UP_RIGHT, 14),
    (layout::UP_LEFT, 16),
];

/// The tiles of one overlay, at most four (two edges plus none, or four
/// corners).
#[derive(Clone, Copy, Default)]
pub struct OverlayTiles {
    pub index: [usize; 4],
    pub len: usize,
}

impl OverlayTiles {
    fn one(tile: usize) -> Self {
        Self {
            index: [tile, 0, 0, 0],
            len: 1,
        }
    }

    fn push(&mut self, tile: usize) {
        if self.len < 4 {
            self.index[self.len] = tile;
            self.len += 1;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.index[..self.len].iter().copied()
    }
}

/// The tiles for `method=overlay`: `edges` are the sides
/// (`layout::LEFT | RIGHT | UP | DOWN`) with a matching neighbour and
/// `corners` the diagonal ones (`UP_LEFT | ...`), which only count where
/// neither adjacent edge is set.
pub fn overlay_tiles(edges: u8, corners: u8) -> OverlayTiles {
    let edges = edges & (layout::LEFT | layout::RIGHT | layout::UP | layout::DOWN);
    let mut out = OverlayTiles::default();
    if let Some(&(_, tile)) = OVERLAY_EDGE_TILES.iter().find(|(m, _)| *m == edges) {
        out = OverlayTiles::one(tile);
    } else if edges == layout::LEFT | layout::RIGHT {
        out.push(9);
        out.push(7);
    } else if edges == layout::UP | layout::DOWN {
        out.push(15);
        out.push(1);
    }
    for (bit, tile) in OVERLAY_CORNER_TILES {
        let (a, b) = match bit {
            layout::UP_LEFT => (layout::UP, layout::LEFT),
            layout::UP_RIGHT => (layout::UP, layout::RIGHT),
            layout::DOWN_LEFT => (layout::DOWN, layout::LEFT),
            _ => (layout::DOWN, layout::RIGHT),
        };
        if corners & bit != 0 && edges & (a | b) == 0 {
            out.push(tile);
        }
    }
    out
}

impl BlockCtm<'_> {
    /// The emissive sprite drawn full-bright over a quad of `texture`.
    #[inline]
    pub fn emissive(&self, texture: TextureId) -> Option<AtlasRegion> {
        if !self.emissive {
            return None;
        }
        self.table.emissive.get(texture.index()).copied().flatten()
    }

    /// Whether `other` triggers overlay rule `rule_id`.
    fn connects(&self, rule_id: u16, rule: &Rule, other: BlockState) -> bool {
        let entry = self
            .slot
            .states
            .get(u32::from(other) as usize)
            .copied()
            .unwrap_or(super::NO_ENTRY);
        if super::list(&self.slot.lists, entry.connects).contains(&rule_id) {
            return true;
        }
        !rule.connect_tiles.is_empty() && {
            let tiles = super::list(&self.slot.lists, entry.tiles);
            rule.connect_tiles.iter().any(|t| tiles.contains(t))
        }
    }

    /// Hands `emit` each overlay the face takes, in rule order.
    #[allow(clippy::too_many_arguments)]
    pub fn overlays(
        &self,
        texture: TextureId,
        positions: &[[f32; 3]; 4],
        uvs: &[[f32; 2]; 4],
        direction: Option<Direction>,
        cullface: Option<Direction>,
        pos: [i32; 3],
        block_at: &impl Fn([i32; 3]) -> BlockState,
        biome_at: &impl Fn([i32; 3]) -> u32,
        emit: &mut impl FnMut(Overlay),
    ) {
        let Some(direction) = direction else { return };
        if !self.pack || !self.table.any_overlay {
            return;
        }
        let table = self.table;
        let texture = texture.index();
        let block_rules = super::list(&self.slot.lists, self.entry.pack);
        let tile_rules = table
            .by_texture
            .get(texture)
            .map_or(&[][..], |&offset| super::list(&table.lists, offset));
        let by_block =
            !block_rules.is_empty() && !table.block_exempt.get(texture).copied().unwrap_or(false);
        let candidates = tile_rules
            .iter()
            .copied()
            .filter(|&r| {
                let rule = &table.rules[usize::from(r)];
                !rule.has_blocks || block_rules.contains(&r)
            })
            .chain(
                block_rules
                    .iter()
                    .copied()
                    .filter(|&r| by_block && !table.rules[usize::from(r)].has_tiles),
            );
        let mut frame = None;
        let mut count = 0;
        for rule_id in candidates {
            let rule = &table.rules[usize::from(rule_id)];
            if !rule.method.is_overlay() || !self.in_limits(rule, direction, pos, biome_at) {
                continue;
            }
            let Some(frame) = *frame.get_or_insert_with(|| Frame::of(positions, uvs, direction))
            else {
                return;
            };
            let Some(tiles) =
                self.overlay_tiles(rule_id, rule, frame, direction, cullface, pos, block_at)
            else {
                continue;
            };
            for index in tiles.iter() {
                let Some(&Tile::Sprite(region)) = rule.tiles.get(index) else {
                    continue;
                };
                emit(Overlay {
                    region,
                    tint: rule.tint,
                    translucent: rule.translucent,
                });
                count += 1;
            }
            if count >= MAX_OVERLAYS {
                return;
            }
        }
    }

    /// The tile one overlay rule draws on a face, if its neighbours call for
    /// one.
    #[allow(clippy::too_many_arguments)]
    fn overlay_tiles(
        &self,
        rule_id: u16,
        rule: &Rule,
        frame: Frame,
        direction: Direction,
        cullface: Option<Direction>,
        pos: [i32; 3],
        block_at: &impl Fn([i32; 3]) -> BlockState,
    ) -> Option<OverlayTiles> {
        let front = cullface.is_some();
        let block_at = |rel: [i32; 3]| self.read(pos, rel, block_at);
        // A neighbour joins when it matches and its own face shows.
        let joined = |offset: [i32; 3]| {
            self.connects(rule_id, rule, block_at(offset))
                && !(front && self.connects(rule_id, rule, block_at(add(offset, frame.normal))))
        };
        let (right, down) = (frame.right, frame.down);
        let (left, up) = (neg(right), neg(down));
        let mut edges = 0u8;
        for (bit, offset) in [
            (layout::LEFT, left),
            (layout::RIGHT, right),
            (layout::UP, up),
            (layout::DOWN, down),
        ] {
            if joined(offset) {
                edges |= bit;
            }
        }
        if rule.method == Method::Overlay {
            let mut corners = 0u8;
            for (bit, offset) in [
                (layout::UP_LEFT, add(up, left)),
                (layout::UP_RIGHT, add(up, right)),
                (layout::DOWN_LEFT, add(down, left)),
                (layout::DOWN_RIGHT, add(down, right)),
            ] {
                if joined(offset) {
                    corners |= bit;
                }
            }
            let tiles = overlay_tiles(edges, corners);
            return (tiles.len > 0).then_some(tiles);
        }
        if edges == 0 {
            return None;
        }
        let index = match rule.method {
            Method::OverlayCtm => {
                let mut mask = edges;
                for (bit, needs, offset) in [
                    (layout::UP_LEFT, layout::UP | layout::LEFT, add(up, left)),
                    (layout::UP_RIGHT, layout::UP | layout::RIGHT, add(up, right)),
                    (
                        layout::DOWN_LEFT,
                        layout::DOWN | layout::LEFT,
                        add(down, left),
                    ),
                    (
                        layout::DOWN_RIGHT,
                        layout::DOWN | layout::RIGHT,
                        add(down, right),
                    ),
                ] {
                    if edges & needs == needs && joined(offset) {
                        mask |= bit;
                    }
                }
                usize::from(layout::ctm_tile(mask))
            }
            Method::OverlayFixed => 0,
            Method::OverlayRandom => usize::from(pick_random(rule, direction, pos)?),
            Method::OverlayRepeat => {
                let (w, h) = (rule.width.max(1) as i32, rule.height.max(1) as i32);
                let x = dot(pos, right).rem_euclid(w);
                let y = dot(pos, down).rem_euclid(h);
                (y * w + x) as usize
            }
            _ => return None,
        };
        Some(OverlayTiles::one(index))
    }
}
