//! Eternal: connected textures, built in (the Continuity and Fusion mods'
//! job on Fabric). Two sources of rules:
//!
//! - resource packs' OptiFine-format `optifine/ctm/**/*.properties`
//!   ([`properties`]), whose tiles are packed into the block atlas;
//! - connected glass: glass, stained glass, tinted glass and their panes, whose
//!   47 tiles are made at load from whatever glass texture is loaded
//!   ([`glass`]). A pack's own rule for a block comes first.
//!
//! Everything the mesher needs is worked out when the atlas is built
//! ([`build`]) and, per block-state table, the first time a chunk meshes
//! ([`SlotTable`]); per face it's table lookups and neighbour reads, with no
//! strings, hashing or allocation.

pub(crate) mod build;
pub(crate) mod emissive;
pub mod glass;
pub mod layout;
pub(crate) mod overlay;
pub(crate) mod panes;
pub mod properties;

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use pomme_block::BlockState;

use self::properties::{BlockMatch, Connect, Method, Symmetry};
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::block::BlockStateTable;
use crate::world::block::model::{Direction, TextureId};
use crate::world::block::render_assets::{BlockRenderView, ModelSeed};

static CONNECTED_TEXTURES: AtomicBool = AtomicBool::new(true);
static CONNECTED_GLASS: AtomicBool = AtomicBool::new(true);

/// Sets Video Settings' Connected Textures (resource packs' rules) and
/// Connected Glass; true when either changed, so every column meshes again.
pub fn set_options(connected_textures: bool, connected_glass: bool) -> bool {
    let a = CONNECTED_TEXTURES.swap(connected_textures, Ordering::Relaxed) != connected_textures;
    (CONNECTED_GLASS.swap(connected_glass, Ordering::Relaxed) != connected_glass) | a
}

static EMISSIVE_TEXTURES: AtomicBool = AtomicBool::new(true);

/// Sets Video Settings' Emissive Textures; true when it changed, so every
/// column meshes again.
pub fn set_emissive(on: bool) -> bool {
    EMISSIVE_TEXTURES.swap(on, Ordering::Relaxed) != on
}

fn emissive_on() -> bool {
    EMISSIVE_TEXTURES.load(Ordering::Relaxed)
}

fn pack_rules_on() -> bool {
    CONNECTED_TEXTURES.load(Ordering::Relaxed)
}

fn glass_on() -> bool {
    CONNECTED_GLASS.load(Ordering::Relaxed)
}

/// What one of a rule's tiles draws.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Tile {
    Sprite(AtlasRegion),
    /// The face's own texture.
    Default,
    /// The next rule decides.
    Skip,
}

/// A rule, resolved against the atlas.
pub(crate) struct Rule {
    pub method: Method,
    /// For the 47-tile methods (compact included), one per case.
    pub tiles: Box<[Tile]>,
    pub faces: u8,
    pub connect: Connect,
    pub heights: Box<[(i32, i32)]>,
    /// Running totals of the random method's weights.
    pub cumulative: Box<[u32]>,
    pub random_loops: u32,
    pub symmetry: Symmetry,
    pub width: u32,
    pub height: u32,
    /// Matched by texture, and so listed in [`CtmTable::by_texture`].
    pub has_tiles: bool,
    /// Matched by block too, which [`SlotTable`] lists per state.
    pub has_blocks: bool,
    /// Built-in connected glass, for faces drawing one of these textures
    /// (`TextureId` indices, sorted).
    pub builtin_textures: Option<Box<[u16]>>,
    /// The biomes it is limited to (names), empty for any.
    pub biomes: Box<[Box<str>]>,
    /// Overlays: the textures a neighbour's model draws that trigger it
    /// (sorted); neighbours by block are in [`CtmTable::overlay_blocks`].
    pub connect_tiles: Box<[u16]>,
    pub translucent: bool,
    pub tint: overlay::OverlayTint,
    pub inner_seams: bool,
}

/// Every connected-texture rule of the loaded resources, with what the atlas
/// made of them.
pub struct CtmTable {
    pub(crate) rules: Vec<Rule>,
    /// Per `TextureId` index: an offset into `lists`, 0 for none.
    by_texture: Vec<u32>,
    /// Length-prefixed rule lists.
    lists: Vec<u16>,
    /// Per `TextureId` index: block-matched rules leave it alone (pane
    /// edges).
    block_exempt: Vec<bool>,
    /// Pack rules by the block they match, highest priority first.
    block_rules: std::collections::HashMap<String, Vec<(u16, BlockMatch)>>,
    /// Built-in glass rules by block.
    builtin_blocks: std::collections::HashMap<String, u16>,
    /// Textures `connect=tile` rules compare neighbours by, sorted.
    tile_connect: Vec<u16>,
    any_pack: bool,
    any_builtin: bool,
    any_tile_rules: bool,
    /// Overlay rules' `connectBlocks`, by block.
    overlay_blocks: std::collections::HashMap<String, Vec<(u16, BlockMatch)>>,
    any_overlay: bool,
    /// Per `TextureId` index: the emissive sprite drawn over it, if any.
    emissive: Vec<Option<AtlasRegion>>,
    any_emissive: bool,
    /// Per block-state table slot, built on first use.
    slots: Box<[OnceLock<SlotTable>]>,
}

/// More version tables than there are.
const MAX_SLOTS: usize = 64;

/// One block-state table's per-state view of the rules.
struct SlotTable {
    states: Box<[StateEntry]>,
    /// Length-prefixed lists: pack rules per state, and per state the
    /// `tile_connect` textures its model draws.
    lists: Vec<u16>,
}

#[derive(Clone, Copy)]
struct StateEntry {
    /// Offset into `lists` of the pack rules matching the block, 0 for none.
    pack: u32,
    /// Offset into `lists` of its `tile_connect` textures, 0 for none.
    tiles: u32,
    /// Its built-in glass rule, `u16::MAX` for none.
    builtin: u16,
    /// Its `axis` property, which turns the faces `faces` names.
    axis: Axis,
    /// Which block it is, one number per block id, so `connect=block` is a
    /// compare; `u32::MAX` when unknown.
    class: u32,
    /// Offset into `lists` of the overlay rules whose `connectBlocks` it
    /// matches, 0 for none.
    connects: u32,
    /// Its model draws a texture that has an emissive sprite.
    emissive: bool,
}

const NO_ENTRY: StateEntry = StateEntry {
    pack: 0,
    tiles: 0,
    builtin: u16::MAX,
    axis: Axis::Y,
    class: u32::MAX,
    connects: 0,
    emissive: false,
};

/// A list from `lists` at `offset` (0 is the empty list).
fn list(lists: &[u16], offset: u32) -> &[u16] {
    if offset == 0 {
        return &[];
    }
    let start = offset as usize;
    let len = usize::from(lists[start - 1]);
    &lists[start..start + len]
}

/// Appends `items` as a list; its offset, or 0 when empty.
fn push_list(lists: &mut Vec<u16>, items: &[u16]) -> u32 {
    if items.is_empty() {
        return 0;
    }
    if lists.is_empty() {
        // Offset 0 means none.
        lists.push(0);
    }
    lists.push(items.len() as u16);
    let offset = lists.len() as u32;
    lists.extend_from_slice(items);
    offset
}

impl Default for CtmTable {
    fn default() -> Self {
        Self::new(
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Default::default(),
            Default::default(),
        )
    }
}

impl CtmTable {
    pub(crate) fn new(
        rules: Vec<Rule>,
        texture_rules: Vec<Vec<u16>>,
        block_exempt: Vec<bool>,
        tile_connect: Vec<u16>,
        block_rules: std::collections::HashMap<String, Vec<(u16, BlockMatch)>>,
        builtin_blocks: std::collections::HashMap<String, u16>,
    ) -> Self {
        let mut lists = Vec::new();
        let by_texture = texture_rules
            .iter()
            .map(|rules| push_list(&mut lists, rules))
            .collect();
        let any_pack = rules.iter().any(|r| r.builtin_textures.is_none());
        let any_builtin = rules.iter().any(|r| r.builtin_textures.is_some());
        let any_tile_rules = texture_rules.iter().any(|r| !r.is_empty());
        Self {
            rules,
            by_texture,
            lists,
            block_exempt,
            block_rules,
            builtin_blocks,
            tile_connect,
            any_pack,
            any_builtin,
            any_tile_rules,
            overlay_blocks: Default::default(),
            any_overlay: false,
            emissive: Vec::new(),
            any_emissive: false,
            slots: (0..MAX_SLOTS).map(|_| OnceLock::new()).collect(),
        }
    }

    /// Adds the overlay rules' `connectBlocks` and the emissive sprites.
    pub(crate) fn with_extras(
        mut self,
        overlay_blocks: std::collections::HashMap<String, Vec<(u16, BlockMatch)>>,
        emissive: Vec<Option<AtlasRegion>>,
    ) -> Self {
        self.any_overlay = self.rules.iter().any(|r| r.method.is_overlay());
        self.overlay_blocks = overlay_blocks;
        self.any_emissive = emissive.iter().any(Option::is_some);
        self.emissive = emissive;
        self
    }

    /// How many rules there are, pack and built-in.
    pub fn rule_count(&self) -> (usize, usize) {
        let builtin = self
            .rules
            .iter()
            .filter(|r| r.builtin_textures.is_some())
            .count();
        (self.rules.len() - builtin, builtin)
    }

    /// What the mesher needs for one block: `None` (the usual case) when no
    /// rule can touch it.
    #[inline]
    pub(crate) fn block<'a>(
        &'a self,
        registry: BlockRenderView<'_>,
        state: BlockState,
    ) -> Option<BlockCtm<'a>> {
        let pack = self.any_pack && pack_rules_on();
        let glass = self.any_builtin && glass_on();
        if !pack && !glass {
            return None;
        }
        let table = registry.block_state_table();
        let slot = self
            .slots
            .get(table.table_slot())?
            .get_or_init(|| self.build_slot(registry));
        let entry = slot
            .states
            .get(u32::from(state) as usize)
            .copied()
            .unwrap_or(NO_ENTRY);
        let has_builtin = glass && entry.builtin != u16::MAX;
        let emissive = entry.emissive && emissive_on();
        if !has_builtin && !emissive && !(pack && (entry.pack != 0 || self.any_tile_rules)) {
            return None;
        }
        let data = table.block_state_data(state);
        Some(BlockCtm {
            table: self,
            slot,
            states: table,
            state,
            id: data.id(),
            entry,
            pack,
            glass: has_builtin,
            emissive,
            around: Around::default(),
        })
    }

    fn build_slot(&self, registry: BlockRenderView<'_>) -> SlotTable {
        let table = registry.block_state_table();
        let mut lists = Vec::new();
        let mut deduped: std::collections::HashMap<Vec<u16>, u32> = Default::default();
        let mut intern = |lists: &mut Vec<u16>, items: Vec<u16>| -> u32 {
            if items.is_empty() {
                return 0;
            }
            *deduped
                .entry(items)
                .or_insert_with_key(|items| push_list(lists, items))
        };
        let mut classes: std::collections::HashMap<&'static str, u32> = Default::default();
        let states = (0..table.state_count() as u32)
            .map(|id| {
                let Some(state) = table.try_state(id) else {
                    return NO_ENTRY;
                };
                let data = table.block_state_data(state);
                let properties = data.properties();
                let pack: Vec<u16> = self
                    .block_rules
                    .get(data.id())
                    .into_iter()
                    .flatten()
                    .filter(|(_, m)| m.matches_properties(|key| properties.get(key)))
                    .map(|&(rule, _)| rule)
                    .collect();
                let builtin = self
                    .builtin_blocks
                    .get(data.id())
                    .copied()
                    .unwrap_or(u16::MAX);
                let (tiles, emissive) = if self.tile_connect.is_empty() && !self.any_emissive {
                    (Vec::new(), false)
                } else {
                    let mut all: Vec<u16> = registry
                        .model_quads(state, ModelSeed::First)
                        .into_iter()
                        .flatten()
                        .map(|quad| quad.texture.index() as u16)
                        .collect();
                    all.sort_unstable();
                    all.dedup();
                    let emissive = all.iter().any(|&t| {
                        self.emissive
                            .get(usize::from(t))
                            .is_some_and(Option::is_some)
                    });
                    all.retain(|t| self.tile_connect.binary_search(t).is_ok());
                    (all, emissive)
                };
                let connects: Vec<u16> = if self.any_overlay {
                    self.overlay_blocks
                        .get(data.id())
                        .into_iter()
                        .flatten()
                        .filter(|(_, m)| m.matches_properties(|key| properties.get(key)))
                        .map(|&(rule, _)| rule)
                        .collect()
                } else {
                    Vec::new()
                };
                let next_class = classes.len() as u32;
                let class = *classes.entry(data.id()).or_insert(next_class);
                StateEntry {
                    class,
                    pack: intern(&mut lists, pack),
                    tiles: intern(&mut lists, tiles),
                    connects: intern(&mut lists, connects),
                    emissive,
                    builtin,
                    axis: match properties.get("axis") {
                        Some("x") => Axis::X,
                        Some("z") => Axis::Z,
                        _ => Axis::Y,
                    },
                }
            })
            .collect();
        SlotTable { states, lists }
    }
}

/// How far a pane's centre piece's U moves to show the frame column at the
/// end of a wall, from whether its arms join to the left and to the right.
fn pane_end_shift(left: bool, right: bool) -> Option<f32> {
    match (left, right) {
        (false, true) => Some(-7.0 / 16.0),
        (true, false) => Some(7.0 / 16.0),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    X,
    Y,
    Z,
}

/// One block's connected-texture state, for each of its quads.
pub(crate) struct BlockCtm<'a> {
    table: &'a CtmTable,
    slot: &'a SlotTable,
    states: BlockStateTable,
    state: BlockState,
    id: &'static str,
    entry: StateEntry,
    pack: bool,
    glass: bool,
    /// Emissive sprites draw over this block's faces.
    emissive: bool,
    /// The states around the block, read once each however many faces ask.
    around: Around,
}

/// The 3x3x3 states around a block, filled as they are read.
struct Around([Cell<Option<BlockState>>; 27]);

impl Default for Around {
    fn default() -> Self {
        Self(std::array::from_fn(|_| Cell::new(None)))
    }
}

/// A face's texture axes in the world: its outward normal, and the ways
/// its texture's right and down run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    pub normal: [i32; 3],
    pub right: [i32; 3],
    pub down: [i32; 3],
}

fn add(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn neg(a: [i32; 3]) -> [i32; 3] {
    [-a[0], -a[1], -a[2]]
}

fn dot(a: [i32; 3], b: [i32; 3]) -> i32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The unit axis `v` mostly runs along.
fn snap(v: [f32; 3]) -> [i32; 3] {
    let abs = v.map(f32::abs);
    let axis = if abs[0] >= abs[1] && abs[0] >= abs[2] {
        0
    } else if abs[1] >= abs[2] {
        1
    } else {
        2
    };
    let mut out = [0; 3];
    out[axis] = if v[axis] < 0.0 { -1 } else { 1 };
    out
}

impl Frame {
    /// From a quad's corners and UVs: where U and V grow across it.
    pub fn of(
        positions: &[[f32; 3]; 4],
        uvs: &[[f32; 2]; 4],
        direction: Direction,
    ) -> Option<Self> {
        let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let e1 = sub(positions[1], positions[0]);
        let e2 = sub(positions[3], positions[0]);
        let (du1, dv1) = (uvs[1][0] - uvs[0][0], uvs[1][1] - uvs[0][1]);
        let (du2, dv2) = (uvs[3][0] - uvs[0][0], uvs[3][1] - uvs[0][1]);
        let det = du1 * dv2 - du2 * dv1;
        if det.abs() < 1e-9 {
            return None;
        }
        let along =
            |a: f32, b: f32| -> [f32; 3] { std::array::from_fn(|i| (e1[i] * a - e2[i] * b) / det) };
        // dP/du = (e1 dv2 - e2 dv1) / det, dP/dv = (e2 du1 - e1 du2) / det.
        let right = snap(along(dv2, dv1));
        let down = snap(along(-du2, -du1));
        let normal = direction.offset();
        (dot(right, normal) == 0 && dot(down, normal) == 0 && dot(right, down) == 0).then_some(
            Self {
                normal,
                right,
                down,
            },
        )
    }
}

/// A stable hash of a block position and a salt.
fn position_hash(pos: [i32; 3], salt: u32) -> u32 {
    let mut h = (pos[0] as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (pos[1] as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (pos[2] as u32 as u64).wrapping_mul(0x1656_67B1_9E37_79F9)
        ^ u64::from(salt).wrapping_mul(0x27D4_EB2F_1656_67C5);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 32) as u32
}

/// The random method's tile for a face at `pos`; `None` with no weights.
fn pick_random(rule: &Rule, direction: Direction, pos: [i32; 3]) -> Option<u8> {
    let face = match rule.symmetry {
        Symmetry::None => direction as u32,
        Symmetry::Opposite => direction as u32 / 2,
        Symmetry::All => 0,
    };
    let mut hash = position_hash(pos, face);
    for loop_ in 0..rule.random_loops {
        hash = position_hash([hash as i32, loop_ as i32, 0], face);
    }
    let total = rule.cumulative.last().copied().unwrap_or(0);
    if total == 0 {
        return None;
    }
    let pick = hash % total;
    Some(rule.cumulative.partition_point(|&c| c <= pick) as u8)
}

impl BlockCtm<'_> {
    /// Whether the rule's `faces`, `heights` and `biomes` take this face.
    fn in_limits(
        &self,
        rule: &Rule,
        direction: Direction,
        pos: [i32; 3],
        biome_at: &impl Fn([i32; 3]) -> u32,
    ) -> bool {
        rule.faces & (1 << self.rotated_face(direction) as u8) != 0
            && (rule.heights.is_empty()
                || rule
                    .heights
                    .iter()
                    .any(|&(low, high)| (low..=high).contains(&pos[1])))
            && (rule.biomes.is_empty() || overlay::biome_in(&rule.biomes, biome_at(pos)))
    }

    /// The sprite a quad of this block draws instead of its own, if any.
    /// `block_at` reads the world.
    #[allow(clippy::too_many_arguments)]
    pub fn region(
        &self,
        texture: TextureId,
        positions: &[[f32; 3]; 4],
        uvs: &[[f32; 2]; 4],
        direction: Option<Direction>,
        cullface: Option<Direction>,
        pos: [i32; 3],
        block_at: &impl Fn([i32; 3]) -> BlockState,
        biome_at: &impl Fn([i32; 3]) -> u32,
    ) -> Option<AtlasRegion> {
        let direction = direction?;
        let texture = texture.index();
        let table = self.table;
        let mut frame = None;
        let mut try_rule = |rule_id: u16| -> Option<Tile> {
            let rule = &table.rules[usize::from(rule_id)];
            let frame = *frame.get_or_insert_with(|| Frame::of(positions, uvs, direction));
            self.apply(
                rule, texture, frame?, direction, cullface, pos, block_at, biome_at,
            )
        };
        let decided = |tile: Tile| match tile {
            Tile::Sprite(region) => Some(Some(region)),
            Tile::Default => Some(None),
            Tile::Skip => None,
        };
        if self.pack {
            let block_rules = list(&self.slot.lists, self.entry.pack);
            let tile_rules = table
                .by_texture
                .get(texture)
                .map_or(&[][..], |&offset| list(&table.lists, offset));
            for &rule in tile_rules {
                if table.rules[usize::from(rule)].has_blocks && !block_rules.contains(&rule) {
                    continue;
                }
                if let Some(result) = try_rule(rule).and_then(decided) {
                    return result;
                }
            }
            if !block_rules.is_empty() && !table.block_exempt.get(texture).copied().unwrap_or(false)
            {
                for &rule in block_rules {
                    if table.rules[usize::from(rule)].has_tiles {
                        continue;
                    }
                    if let Some(result) = try_rule(rule).and_then(decided) {
                        return result;
                    }
                }
            }
            // A pack's own rule for the block, even one that left this
            // face alone, keeps the built-in glass off it.
            if !block_rules.is_empty() || !tile_rules.is_empty() {
                return None;
            }
        }
        if self.glass {
            let rule = &table.rules[usize::from(self.entry.builtin)];
            if rule
                .builtin_textures
                .as_deref()
                .is_some_and(|t| t.binary_search(&(texture as u16)).is_ok())
            {
                return try_rule(self.entry.builtin).and_then(decided).flatten();
            }
        }
        None
    }

    /// The face as `faces` reads it: rotated for a block with an `axis`, so
    /// a log's ends are its top and bottom.
    fn rotated_face(&self, direction: Direction) -> Direction {
        use Direction::*;
        match (self.entry.axis, direction) {
            (Axis::Y, d) => d,
            (Axis::X, East) => Up,
            (Axis::X, West) => Down,
            (Axis::X, Up) => East,
            (Axis::X, Down) => West,
            (Axis::Z, South) => Up,
            (Axis::Z, North) => Down,
            (Axis::Z, Up) => South,
            (Axis::Z, Down) => North,
            (_, d) => d,
        }
    }

    /// Whether a quad is a pane's top or bottom edge strip lying against an
    /// identical pane: connected glass leaves it out, so a stacked wall has
    /// no line across it.
    pub fn hides_edge(
        &self,
        direction: Option<Direction>,
        cullface: Option<Direction>,
        pos: [i32; 3],
        block_at: &impl Fn([i32; 3]) -> BlockState,
    ) -> bool {
        if !self.glass || cullface.is_some() {
            return false;
        }
        let rel = match direction {
            Some(Direction::Up) => [0, 1, 0],
            Some(Direction::Down) => [0, -1, 0],
            _ => return false,
        };
        self.id.ends_with("_pane") && self.read(pos, rel, block_at) == self.state
    }

    /// A pane's two-pixel centre piece, at the end of a wall (one arm
    /// joined, the other not), takes its UVs from the texture's frame
    /// columns, so the wall has a frame down its outer end as a glass block's
    /// does. `None` for every other quad.
    pub fn pane_end_uvs(
        &self,
        texture: TextureId,
        positions: &[[f32; 3]; 4],
        uvs: &[[f32; 2]; 4],
        direction: Option<Direction>,
        cullface: Option<Direction>,
    ) -> Option<[[f32; 2]; 4]> {
        const HALF: f32 = 1.0 / 16.0;
        let direction = direction?;
        if !self.glass || cullface.is_some() || !self.id.ends_with("_pane") {
            return None;
        }
        if self.pack && self.entry.pack != 0 {
            return None;
        }
        let rule = &self.table.rules[usize::from(self.entry.builtin)];
        if !rule
            .builtin_textures
            .as_deref()
            .is_some_and(|t| t.binary_search(&(texture.index() as u16)).is_ok())
        {
            return None;
        }
        let (lo, hi) = uvs.iter().fold((f32::MAX, f32::MIN), |(lo, hi), uv| {
            (lo.min(uv[0]), hi.max(uv[0]))
        });
        if (lo - 7.0 * HALF).abs() > 1e-4 || (hi - 9.0 * HALF).abs() > 1e-4 {
            return None;
        }
        let right = Frame::of(positions, uvs, direction)?.right;
        let arm = |axis: [i32; 3]| {
            let name = match axis {
                [1, 0, 0] => "east",
                [-1, 0, 0] => "west",
                [0, 0, 1] => "south",
                [0, 0, -1] => "north",
                _ => return None,
            };
            Some(
                self.states
                    .block_state_data(self.state)
                    .properties()
                    .get(name)
                    == Some("true"),
            )
        };
        let shift = pane_end_shift(arm(neg(right))?, arm(right)?)?;
        Some(uvs.map(|[u, v]| [u + shift, v]))
    }

    /// The state `rel` blocks from `pos` (each axis -1 to 1), read from the
    /// world the first time.
    #[inline]
    fn read(
        &self,
        pos: [i32; 3],
        rel: [i32; 3],
        block_at: &impl Fn([i32; 3]) -> BlockState,
    ) -> BlockState {
        let slot = &self.around.0[((rel[0] + 1) + 3 * (rel[1] + 1) + 9 * (rel[2] + 1)) as usize];
        if let Some(state) = slot.get() {
            return state;
        }
        let state = block_at(add(pos, rel));
        slot.set(Some(state));
        state
    }

    /// Whether `other` joins this block under `rule`'s `connect`.
    fn same(&self, rule: &Rule, texture: usize, other: BlockState) -> bool {
        match rule.connect {
            Connect::State => other == self.state,
            Connect::Block => {
                other == self.state || {
                    let class = self
                        .slot
                        .states
                        .get(u32::from(other) as usize)
                        .map_or(u32::MAX, |e| e.class);
                    if class != u32::MAX && self.entry.class != u32::MAX {
                        class == self.entry.class
                    } else {
                        std::ptr::eq(self.states.block_state_data(other).id(), self.id)
                    }
                }
            }
            Connect::Tile => {
                let entry = self
                    .slot
                    .states
                    .get(u32::from(other) as usize)
                    .copied()
                    .unwrap_or(NO_ENTRY);
                list(&self.slot.lists, entry.tiles).contains(&(texture as u16))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply(
        &self,
        rule: &Rule,
        texture: usize,
        frame: Frame,
        direction: Direction,
        cullface: Option<Direction>,
        pos: [i32; 3],
        block_at: &impl Fn([i32; 3]) -> BlockState,
        biome_at: &impl Fn([i32; 3]) -> u32,
    ) -> Option<Tile> {
        // Overlays draw over the face, and leave its own tile alone.
        if rule.method.is_overlay() || !self.in_limits(rule, direction, pos, biome_at) {
            return Some(Tile::Skip);
        }
        // A face on the block's boundary only joins a neighbour whose own
        // face shows: one with the same block in front of it is buried.
        let front = cullface.is_some();
        let block_at = |rel: [i32; 3]| self.read(pos, rel, block_at);
        let joined = |offset: [i32; 3]| {
            self.same(rule, texture, block_at(offset))
                && !(front && self.same(rule, texture, block_at(add(offset, frame.normal))))
        };
        let (right, down) = (frame.right, frame.down);
        let (left, up) = (neg(right), neg(down));
        let index = match rule.method {
            Method::Ctm | Method::CtmCompact => {
                let mut mask = 0u8;
                for (bit, offset) in [
                    (layout::LEFT, left),
                    (layout::RIGHT, right),
                    (layout::UP, up),
                    (layout::DOWN, down),
                ] {
                    if joined(offset) {
                        mask |= bit;
                    }
                }
                for (bit, edges, offset) in [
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
                    if mask & edges == edges && (rule.inner_seams || joined(offset)) {
                        mask |= bit;
                    }
                }
                layout::ctm_tile(mask)
            }
            Method::Horizontal => layout::horizontal_tile(joined(left), joined(right)),
            Method::Vertical => layout::vertical_tile(joined(up), joined(down)),
            Method::HorizontalVertical => layout::horizontal_vertical_tile(
                joined(left),
                joined(right),
                joined(up),
                joined(down),
            ),
            Method::VerticalHorizontal => layout::vertical_horizontal_tile(
                joined(left),
                joined(right),
                joined(up),
                joined(down),
            ),
            Method::Top => {
                if frame.normal[1] != 0 || !self.same(rule, texture, block_at([0, 1, 0])) {
                    return Some(Tile::Default);
                }
                0
            }
            Method::Fixed => 0,
            Method::Random => match pick_random(rule, direction, pos) {
                Some(index) => index,
                None => return Some(Tile::Default),
            },
            Method::Repeat => {
                let (w, h) = (rule.width.max(1) as i32, rule.height.max(1) as i32);
                let x = dot(pos, right).rem_euclid(w);
                let y = dot(pos, down).rem_euclid(h);
                return rule.tiles.get((y * w + x) as usize).copied();
            }
            _ => return Some(Tile::Skip),
        };
        Some(
            rule.tiles
                .get(usize::from(index))
                .copied()
                .unwrap_or(Tile::Default),
        )
    }
}

#[cfg(test)]
mod tests;
