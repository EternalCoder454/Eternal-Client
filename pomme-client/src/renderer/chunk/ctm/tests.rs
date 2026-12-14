use std::collections::{HashMap, HashSet};

use super::*;
use crate::renderer::chunk::mesher::cube_face_geometry;

#[test]
fn cube_faces_read_their_texture_the_vanilla_way() {
    for direction in Direction::VALUES {
        let (positions, uvs) = cube_face_geometry(direction);
        let frame = Frame::of(&positions, &uvs, direction).unwrap();
        assert_eq!(frame.normal, direction.offset());
        // Sides read upright.
        if !matches!(direction, Direction::Up | Direction::Down) {
            assert_eq!(frame.down, [0, -1, 0], "{direction:?}");
        }
    }
    let frame = |d| {
        let (p, uv) = cube_face_geometry(d);
        Frame::of(&p, &uv, d).unwrap()
    };
    // Seen from outside, north's texture runs west, south's east.
    assert_eq!(frame(Direction::North).right, [-1, 0, 0]);
    assert_eq!(frame(Direction::South).right, [1, 0, 0]);
    assert_eq!(frame(Direction::East).right, [0, 0, -1]);
    assert_eq!(frame(Direction::West).right, [0, 0, 1]);
    assert_eq!(frame(Direction::Up).right, [1, 0, 0]);
    assert_eq!(frame(Direction::Up).down, [0, 0, 1]);
}

#[test]
fn a_quad_with_no_uv_span_has_no_frame() {
    let (positions, _) = cube_face_geometry(Direction::North);
    assert!(Frame::of(&positions, &[[0.5, 0.5]; 4], Direction::North).is_none());
}

fn sprite(index: u16) -> Tile {
    Tile::Sprite(AtlasRegion {
        sprite: index,
        ..AtlasRegion::UNIT
    })
}

fn rule(method: Method, tiles: usize, builtin: Option<u16>) -> Rule {
    Rule {
        method,
        tiles: (0..tiles as u16).map(sprite).collect(),
        faces: properties::ALL_FACES,
        connect: Connect::Block,
        heights: Box::new([]),
        cumulative: Box::new([]),
        random_loops: 0,
        symmetry: Symmetry::None,
        width: 0,
        height: 0,
        has_tiles: false,
        has_blocks: true,
        builtin_textures: builtin.map(|t| vec![t].into_boxed_slice()),
        biomes: Box::new([]),
        connect_tiles: Box::new([]),
        translucent: false,
        tint: overlay::OverlayTint::None,
        inner_seams: false,
    }
}

struct World {
    states: BlockStateTable,
    glass: BlockState,
    blocks: HashSet<[i32; 3]>,
    /// The biome every position reads as.
    biome: u32,
}

impl World {
    /// A 3x3 glass wall in the plane z = 0, x and y 0 to 2.
    fn wall() -> Self {
        let states = BlockStateTable::native();
        let glass = states.first_state_of("glass").unwrap();
        let blocks = (0..3)
            .flat_map(|x| (0..3).map(move |y| [x, y, 0]))
            .collect();
        Self {
            states,
            glass,
            blocks,
            biome: 0,
        }
    }

    fn at(&self, pos: [i32; 3]) -> BlockState {
        if self.blocks.contains(&pos) {
            self.glass
        } else {
            BlockState::AIR
        }
    }

    /// The tile `table`'s rules draw on `pos`'s face toward `direction`.
    fn tile(
        &self,
        table: &CtmTable,
        entry: StateEntry,
        pos: [i32; 3],
        d: Direction,
    ) -> Option<u16> {
        let mut states = vec![NO_ENTRY; self.states.state_count()];
        states[u32::from(self.glass) as usize] = entry;
        let mut lists = Vec::new();
        let pack_list: Vec<u16> = table
            .rules
            .iter()
            .enumerate()
            .filter(|(_, r)| r.builtin_textures.is_none())
            .map(|(i, _)| i as u16)
            .collect();
        let pack = push_list(&mut lists, &pack_list);
        states[u32::from(self.glass) as usize].pack = pack;
        let slot = SlotTable {
            states: states.into(),
            lists,
        };
        let entry = slot.states[u32::from(self.glass) as usize];
        let ctm = BlockCtm {
            table,
            slot: &slot,
            states: self.states,
            state: self.glass,
            id: "glass",
            entry,
            pack: pack != 0,
            glass: entry.builtin != u16::MAX,
            emissive: false,
            around: Default::default(),
        };
        let (positions, uvs) = cube_face_geometry(d);
        ctm.region(
            TextureId::intern("glass"),
            &positions,
            &uvs,
            Some(d),
            Some(d),
            pos,
            &|p| self.at(p),
            &|_| self.biome,
        )
        .map(|region| region.sprite)
    }
}

fn builtin_table() -> CtmTable {
    let glass = TextureId::intern("glass").index() as u16;
    CtmTable::new(
        vec![rule(Method::Ctm, 47, Some(glass))],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        HashMap::new(),
        HashMap::from([("glass".to_string(), 0)]),
    )
}

const BUILTIN: StateEntry = StateEntry {
    builtin: 0,
    ..NO_ENTRY
};

#[test]
fn a_glass_wall_joins_into_one_pane() {
    let world = World::wall();
    let table = builtin_table();
    let tile = |pos, d| world.tile(&table, BUILTIN, pos, d);
    // The middle joins all round.
    assert_eq!(tile([1, 1, 0], Direction::North), Some(26));
    assert_eq!(tile([1, 1, 0], Direction::South), Some(26));
    // Bottom west corner: from the south its neighbours are right and up;
    // from the north (where its texture runs west) left and up.
    assert_eq!(tile([0, 0, 0], Direction::South), Some(37));
    assert_eq!(tile([0, 0, 0], Direction::North), Some(39));
    // The bottom middle: left, right and up.
    assert_eq!(tile([1, 0, 0], Direction::South), Some(38));
}

#[test]
fn a_neighbour_with_glass_in_front_is_buried() {
    let mut world = World::wall();
    let table = builtin_table();
    // Glass in front of the middle's north face hides it, so the middle
    // left block's north face doesn't join it, nor its corners.
    world.blocks.insert([1, 1, -1]);
    let tile = world.tile(&table, BUILTIN, [0, 1, 0], Direction::North);
    let case = layout::CASES[usize::from(tile.unwrap())];
    assert_eq!(case & layout::LEFT, 0);
    assert_ne!(case & layout::UP, 0);
    assert_ne!(case & layout::DOWN, 0);
}

#[test]
fn a_lone_block_stays_framed() {
    let mut world = World::wall();
    world.blocks = HashSet::from([[0, 0, 0]]);
    let table = builtin_table();
    for d in Direction::VALUES {
        assert_eq!(world.tile(&table, BUILTIN, [0, 0, 0], d), Some(0));
    }
}

#[test]
fn every_neighbour_combination_picks_its_tile() {
    // Each of the 256 ways the eight neighbours around a south face can be
    // filled gives the tile of its case.
    let table = builtin_table();
    let mut world = World::wall();
    let around = [
        (layout::LEFT, [-1, 0]),
        (layout::RIGHT, [1, 0]),
        (layout::UP, [0, 1]),
        (layout::DOWN, [0, -1]),
        (layout::UP_LEFT, [-1, 1]),
        (layout::UP_RIGHT, [1, 1]),
        (layout::DOWN_LEFT, [-1, -1]),
        (layout::DOWN_RIGHT, [1, -1]),
    ];
    for mask in 0..=255u8 {
        world.blocks = HashSet::from([[0, 0, 0]]);
        for (bit, [x, y]) in around {
            if mask & bit != 0 {
                world.blocks.insert([x, y, 0]);
            }
        }
        let tile = world.tile(&table, BUILTIN, [0, 0, 0], Direction::South);
        assert_eq!(
            tile,
            Some(u16::from(layout::ctm_tile(mask))),
            "mask {mask:#010b}"
        );
    }
}

#[test]
fn a_pack_rule_comes_before_connected_glass() {
    let world = World::wall();
    let glass = TextureId::intern("glass").index() as u16;
    let table = CtmTable::new(
        vec![
            rule(Method::Ctm, 47, Some(glass)),
            Rule {
                tiles: (100..104).map(sprite).collect(),
                ..rule(Method::Horizontal, 4, None)
            },
        ],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        HashMap::new(),
        HashMap::new(),
    );
    // The middle of the wall joins both ways: the horizontal middle tile.
    assert_eq!(
        world.tile(&table, BUILTIN, [1, 1, 0], Direction::South),
        Some(101)
    );
    assert_eq!(
        world.tile(&table, BUILTIN, [0, 1, 0], Direction::South),
        Some(100)
    );
}

#[test]
fn faces_and_heights_limit_a_rule() {
    let world = World::wall();
    let mut limited = rule(Method::Fixed, 1, None);
    limited.faces = properties::SIDE_FACES;
    limited.heights = Box::new([(1, 1)]);
    let table = CtmTable::new(
        vec![limited],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        HashMap::new(),
        HashMap::new(),
    );
    assert_eq!(
        world.tile(&table, NO_ENTRY, [0, 1, 0], Direction::South),
        Some(0)
    );
    assert_eq!(
        world.tile(&table, NO_ENTRY, [0, 0, 0], Direction::South),
        None
    );
    assert_eq!(world.tile(&table, NO_ENTRY, [0, 1, 0], Direction::Up), None);
}

#[test]
fn repeat_and_random_are_stable() {
    let world = World::wall();
    let mut repeat = rule(Method::Repeat, 4, None);
    repeat.width = 2;
    repeat.height = 2;
    let table = CtmTable::new(
        vec![repeat],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        HashMap::new(),
        HashMap::new(),
    );
    // On a south face x runs right and y up: 2x2 tiles repeat.
    let tile = |pos| world.tile(&table, NO_ENTRY, pos, Direction::South);
    assert_eq!(tile([0, 0, 0]), tile([2, 2, 0]));
    assert_ne!(tile([0, 0, 0]), tile([1, 0, 0]));
    assert_ne!(tile([0, 0, 0]), tile([0, 1, 0]));

    let mut random = rule(Method::Random, 3, None);
    random.cumulative = vec![1, 2, 3].into_boxed_slice();
    let table = CtmTable::new(
        vec![random],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        HashMap::new(),
        HashMap::new(),
    );
    let picks: HashSet<_> = (0..3)
        .flat_map(|x| (0..3).map(move |y| [x, y, 0]))
        .map(|pos| world.tile(&table, NO_ENTRY, pos, Direction::South))
        .collect();
    assert!(picks.len() > 1);
    assert_eq!(
        world.tile(&table, NO_ENTRY, [1, 1, 0], Direction::South),
        world.tile(&table, NO_ENTRY, [1, 1, 0], Direction::South)
    );
}

#[test]
fn faces_turn_with_a_logs_axis() {
    let world = World::wall();
    let mut ends = rule(Method::Fixed, 1, None);
    ends.faces = 0b11; // bottom and top
    let table = CtmTable::new(
        vec![ends],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        HashMap::new(),
        HashMap::new(),
    );
    let along_z = StateEntry {
        axis: Axis::Z,
        ..NO_ENTRY
    };
    // A log lying north-south has its ends north and south.
    assert_eq!(
        world.tile(&table, along_z, [0, 0, 0], Direction::South),
        Some(0)
    );
    assert_eq!(
        world.tile(&table, along_z, [0, 0, 0], Direction::North),
        Some(0)
    );
    assert_eq!(world.tile(&table, along_z, [0, 0, 0], Direction::Up), None);
    assert_eq!(
        world.tile(&table, NO_ENTRY, [0, 0, 0], Direction::Up),
        Some(0)
    );
}

#[test]
fn pane_ends_show_the_frame_column() {
    assert_eq!(pane_end_shift(false, true), Some(-7.0 / 16.0));
    assert_eq!(pane_end_shift(true, false), Some(7.0 / 16.0));
    assert_eq!(pane_end_shift(true, true), None);
    assert_eq!(pane_end_shift(false, false), None);
}

/// The biome names every test reads: plains 0, desert 1, badlands 2.
fn set_test_biomes() {
    overlay::set_biome_names(
        ["minecraft:plains", "minecraft:Desert", "minecraft:badlands"]
            .map(String::from)
            .into_iter(),
    );
}

#[test]
fn a_biome_limited_rule_only_draws_in_its_biomes() {
    let mut world = World::wall();
    let mut limited = rule(Method::Fixed, 1, None);
    limited.biomes = vec!["desert".into(), "badlands".into()].into_boxed_slice();
    let table = CtmTable::new(
        vec![limited],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        HashMap::new(),
        HashMap::new(),
    );
    set_test_biomes();
    let tile = |world: &World| world.tile(&table, NO_ENTRY, [1, 1, 0], Direction::South);
    assert_eq!(tile(&world), None, "plains");
    world.biome = 1;
    assert_eq!(tile(&world), Some(0), "desert");
    world.biome = 2;
    assert_eq!(tile(&world), Some(0), "badlands");
    // An id the registry lacks is no biome at all.
    world.biome = 9;
    assert_eq!(tile(&world), None);
}

#[test]
fn inner_seams_join_the_corner_whatever_the_diagonal_is() {
    let mut world = World::wall();
    // The block diagonal up and to the right of the middle is gone.
    world.blocks.remove(&[2, 2, 0]);
    let build = |inner_seams| {
        let mut ctm = rule(Method::Ctm, 47, None);
        ctm.inner_seams = inner_seams;
        CtmTable::new(
            vec![ctm],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            HashMap::new(),
            HashMap::new(),
        )
    };
    let tile = |table: &CtmTable| world.tile(table, NO_ENTRY, [1, 1, 0], Direction::South);
    assert_ne!(tile(&build(false)), Some(26), "a notch shows");
    assert_eq!(tile(&build(true)), Some(26), "seamless");
}

/// A wall of `glass` as the base and `stone` blocks beside it, with one
/// overlay rule that `stone` triggers.
struct OverlayWorld {
    states: BlockStateTable,
    glass: BlockState,
    stone: BlockState,
    blocks: HashMap<[i32; 3], BlockState>,
}

impl OverlayWorld {
    fn new() -> Self {
        let states = BlockStateTable::native();
        let glass = states.first_state_of("glass").unwrap();
        let stone = states.first_state_of("stone").unwrap();
        Self {
            states,
            glass,
            stone,
            blocks: HashMap::from([([1, 1, 0], glass)]),
        }
    }

    /// The sprites `rule` overlays on the base block's face toward `d`.
    fn overlays(&self, rule: Rule, d: Direction, biome: u32) -> Vec<u16> {
        let table = CtmTable::new(
            vec![rule],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            HashMap::new(),
            HashMap::new(),
        )
        .with_extras(HashMap::new(), Vec::new());
        let mut states = vec![NO_ENTRY; self.states.state_count()];
        let mut lists = Vec::new();
        states[u32::from(self.glass) as usize].pack = push_list(&mut lists, &[0]);
        states[u32::from(self.stone) as usize].connects = push_list(&mut lists, &[0]);
        let slot = SlotTable {
            states: states.into(),
            lists,
        };
        let entry = slot.states[u32::from(self.glass) as usize];
        let ctm = BlockCtm {
            table: &table,
            slot: &slot,
            states: self.states,
            state: self.glass,
            id: "glass",
            entry,
            pack: true,
            glass: false,
            emissive: false,
            around: Default::default(),
        };
        let (positions, uvs) = cube_face_geometry(d);
        let mut out = Vec::new();
        ctm.overlays(
            TextureId::intern("glass"),
            &positions,
            &uvs,
            Some(d),
            Some(d),
            [1, 1, 0],
            &|p| self.blocks.get(&p).copied().unwrap_or(BlockState::AIR),
            &|_| biome,
            &mut |o| out.push(o.region.sprite),
        );
        out
    }
}

fn overlay_rule(method: Method, tiles: usize) -> Rule {
    let mut rule = rule(method, tiles, None);
    rule.has_tiles = false;
    rule.has_blocks = true;
    rule
}

#[test]
fn an_overlay_draws_where_a_neighbour_triggers_it() {
    let mut world = OverlayWorld::new();
    let overlay = || overlay_rule(Method::Overlay, 17);
    // Nothing beside the block, nothing drawn.
    assert!(world.overlays(overlay(), Direction::South, 0).is_empty());
    // Seen from the south, +x is the texture's right: edge mask 2.
    world.blocks.insert([2, 1, 0], world.stone);
    assert_eq!(world.overlays(overlay(), Direction::South, 0), [7]);
    // Another edge joins into one tile for the pair (right + up).
    world.blocks.insert([1, 2, 0], world.stone);
    assert_eq!(world.overlays(overlay(), Direction::South, 0), [10]);
    // From the north the same blocks lie on the other sides.
    assert_eq!(world.overlays(overlay(), Direction::North, 0), [11]);
}

#[test]
fn an_overlay_is_buried_under_a_matching_block_in_front() {
    let mut world = OverlayWorld::new();
    world.blocks.insert([2, 1, 0], world.stone);
    world.blocks.insert([2, 1, 1], world.stone);
    assert!(
        world
            .overlays(overlay_rule(Method::Overlay, 17), Direction::South, 0)
            .is_empty()
    );
}

#[test]
fn overlay_methods_pick_their_tiles() {
    let mut world = OverlayWorld::new();
    world.blocks.insert([2, 1, 0], world.stone);
    assert_eq!(
        world.overlays(overlay_rule(Method::OverlayFixed, 1), Direction::South, 0),
        [0]
    );
    // overlay_ctm: the right edge joined is the ctm case for it.
    let case = layout::ctm_tile(layout::RIGHT);
    assert_eq!(
        world.overlays(overlay_rule(Method::OverlayCtm, 47), Direction::South, 0),
        [u16::from(case)]
    );
    // Random picks one of its tiles, the same each time.
    let mut random = overlay_rule(Method::OverlayRandom, 4);
    random.cumulative = Box::new([1, 2, 3, 4]);
    let first = world.overlays(random, Direction::South, 0);
    let mut random = overlay_rule(Method::OverlayRandom, 4);
    random.cumulative = Box::new([1, 2, 3, 4]);
    assert_eq!(first.len(), 1);
    assert_eq!(world.overlays(random, Direction::South, 0), first);
    // Repeat reads its grid by position.
    let mut repeat = overlay_rule(Method::OverlayRepeat, 4);
    repeat.width = 2;
    repeat.height = 2;
    let tile = world.overlays(repeat, Direction::South, 0);
    assert_eq!(tile.len(), 1);
    assert!(tile[0] < 4);
}

#[test]
fn overlays_follow_faces_biomes_and_layer() {
    let mut world = OverlayWorld::new();
    world.blocks.insert([2, 1, 0], world.stone);
    let mut limited = overlay_rule(Method::OverlayFixed, 1);
    limited.faces = properties::SIDE_FACES;
    assert!(world.overlays(limited, Direction::Up, 0).is_empty());
    set_test_biomes();
    let mut swampy = overlay_rule(Method::OverlayFixed, 1);
    swampy.biomes = vec!["desert".into()].into_boxed_slice();
    assert!(world.overlays(swampy, Direction::South, 0).is_empty());
    let mut swampy = overlay_rule(Method::OverlayFixed, 1);
    swampy.biomes = vec!["desert".into()].into_boxed_slice();
    assert_eq!(world.overlays(swampy, Direction::South, 1), [0]);
}

#[test]
fn overlay_tints_come_from_the_tint_properties() {
    use overlay::OverlayTint;
    assert_eq!(OverlayTint::from_properties(-1, None), OverlayTint::None);
    assert_eq!(OverlayTint::from_properties(0, None), OverlayTint::Quad);
    assert_eq!(
        OverlayTint::from_properties(0, Some("grass_block")),
        OverlayTint::Of(crate::world::block::render_assets::Tint::Grass)
    );
    assert_eq!(
        OverlayTint::from_properties(0, Some("oak_leaves")),
        OverlayTint::Of(crate::world::block::render_assets::Tint::Foliage)
    );
}

#[test]
fn the_overlay_layout_follows_the_published_template() {
    use layout::{DOWN, DOWN_LEFT, DOWN_RIGHT, LEFT, RIGHT, UP, UP_LEFT, UP_RIGHT};
    let tiles = |e, c| {
        let t = overlay::overlay_tiles(e, c);
        let mut v: Vec<_> = t.iter().collect();
        v.sort();
        v
    };
    assert!(tiles(0, 0).is_empty());
    // Single edges.
    assert_eq!(tiles(DOWN, 0), [1]);
    assert_eq!(tiles(RIGHT, 0), [7]);
    assert_eq!(tiles(LEFT, 0), [9]);
    assert_eq!(tiles(UP, 0), [15]);
    assert_eq!(tiles(LEFT | RIGHT | UP | DOWN, 0), [8]);
    assert_eq!(tiles(RIGHT | DOWN, 0), [3]);
    assert_eq!(tiles(LEFT | DOWN, 0), [4]);
    assert_eq!(tiles(LEFT | RIGHT | DOWN, 0), [5]);
    assert_eq!(tiles(LEFT | UP | DOWN, 0), [6]);
    assert_eq!(tiles(RIGHT | UP, 0), [10]);
    assert_eq!(tiles(LEFT | UP, 0), [11]);
    assert_eq!(tiles(RIGHT | UP | DOWN, 0), [12]);
    assert_eq!(tiles(LEFT | RIGHT | UP, 0), [13]);
    // Opposite sides take two tiles.
    assert_eq!(tiles(LEFT | RIGHT, 0), [7, 9]);
    assert_eq!(tiles(UP | DOWN, 0), [1, 15]);
    // Lone diagonal neighbours take the corner tiles.
    assert_eq!(tiles(0, DOWN_RIGHT), [0]);
    assert_eq!(tiles(0, DOWN_LEFT), [2]);
    assert_eq!(tiles(0, UP_RIGHT), [14]);
    assert_eq!(tiles(0, UP_LEFT), [16]);
    // A corner next to an edge neighbour is already covered by the edge.
    assert_eq!(tiles(DOWN, DOWN_RIGHT), [1]);
    assert_eq!(tiles(DOWN, UP_LEFT), [1, 16]);
    // Every tile index stays within the 17.
    for e in 0..16u8 {
        for c in [0, UP_LEFT, UP_RIGHT | DOWN_LEFT, 240] {
            assert!(overlay::overlay_tiles(e, c).iter().all(|t| t < 17));
        }
    }
}
