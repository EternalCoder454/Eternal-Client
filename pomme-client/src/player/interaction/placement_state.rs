//! Eternal: client-side prediction of the block state vanilla's
//! `getStateForPlacement` picks for the multi-state blocks the plain
//! single-state prediction can't place (stairs, slabs, pillars, doors, beds,
//! fences, panes, chests, signs, buttons and levers), and of what a few items
//! do to a block they are used on (axe stripping, shovel paths, flint and
//! steel, a water or lava bucket). Every function answers `None` when it is
//! not sure, which leaves today's behaviour: the click swings and the server's
//! block update shows the result.
// TODO: walls (`WallBlock.updateShape` needs voxel shape tests), hanging
// signs, copper scraping and waxing, the neighbours' own reshaping (a stair
// beside the new one, a fence beside the new fence), redstone power for a
// door beyond the first ring of neighbours, and adventure mode's
// `mayUseItemAt`.

use glam::DVec3;
use pomme_block::BlockState;
use pomme_item::ItemStackData;
use pomme_registry::builtin::{DataComponentKind, ItemKind};

use super::place_entity::PlaceWorld;
use super::{
    BlockHitResult, ChunkStore, HitResult, InteractionState, LookDirection, UseResult,
    nearest_looking_directions, play_block_sound, play_placed_or_broken,
};
use crate::audio::AudioEngine;
use crate::physics::aabb::Aabb;
use crate::position::BlockPos;
use crate::world::block::model::Direction;
use crate::world::block::sound::block_sounds_for_id;
use crate::world::block::{BlockStateData, BlockStateTable, BlockTags};

const HORIZONTAL: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

/// Vanilla `Direction.fromYRot`: the horizontal direction a yaw faces.
pub(super) fn horizontal_direction(look: LookDirection) -> Direction {
    let index = ((f64::from(look.y_rot_deg()) / 90.0 + 0.5).floor() as i32) & 3;
    [
        Direction::South,
        Direction::West,
        Direction::North,
        Direction::East,
    ][index as usize]
}

/// Vanilla `Direction.getClockWise` about Y.
fn clockwise(d: Direction) -> Direction {
    d.counter_clockwise().opposite()
}

/// One click on a block with a placeable item in hand.
pub(super) struct Click<'a> {
    pub table: BlockStateTable,
    pub tags: &'a BlockTags,
    pub block_at: &'a dyn Fn(BlockPos) -> BlockState,
    pub clicked: BlockPos,
    pub face: Direction,
    pub location: DVec3,
    pub look: LookDirection,
    pub sneaking: bool,
    pub player: Aabb,
    /// The held item's resource name, which names its block.
    pub item: &'a str,
}

type Writes = Vec<(BlockPos, BlockState)>;

impl Click<'_> {
    fn data(&self, pos: BlockPos) -> &'static BlockStateData {
        self.table.block_state_data((self.block_at)(pos))
    }

    /// `name` with exactly these properties: unlisted `waterlogged` is false
    /// (the cell is air), and a block with any other property is refused.
    fn make(&self, name: &str, props: &[(&str, &str)]) -> Option<BlockState> {
        let first = self.table.first_state_of(name)?;
        let mut all = props.to_vec();
        if self
            .table
            .block_state_data(first)
            .properties()
            .get("waterlogged")
            .is_some()
            && !props.iter().any(|(k, _)| *k == "waterlogged")
        {
            all.push(("waterlogged", "false"));
        }
        let state = self.table.state_with(name, &all)?;
        let count = self
            .table
            .block_state_data(state)
            .properties()
            .entries()
            .count();
        (count == all.len()).then_some(state)
    }

    fn prop(&self, pos: BlockPos, key: &str) -> Option<&'static str> {
        self.data(pos).properties().get(key)
    }

    fn facing_at(&self, pos: BlockPos) -> Option<Direction> {
        Direction::from_str(self.prop(pos, "facing")?)
    }

    /// Vanilla `BlockState.isFaceSturdy` (full support) of the block at
    /// `pos`; `None` where the table doesn't know.
    fn sturdy(&self, pos: BlockPos, face: Direction) -> Option<bool> {
        self.data(pos).is_full_face_sturdy(face)
    }

    /// A full-cube collision shape, vanilla `isCollisionShapeFullBlock`.
    fn full_block(&self, pos: BlockPos) -> Option<bool> {
        let data = self.data(pos);
        if !data.has_collision() {
            return Some(false);
        }
        let mut full = true;
        for face in Direction::VALUES {
            full &= data.is_full_face_sturdy(face)?;
        }
        Some(full)
    }

    /// Vanilla `Block.isExceptionForConnection`.
    fn connection_exception(&self, data: &BlockStateData) -> bool {
        let id = data.id();
        data.is_leaves()
            || id.ends_with("shulker_box")
            || matches!(
                id,
                "barrier" | "carved_pumpkin" | "jack_o_lantern" | "melon" | "pumpkin"
            )
    }

    /// The writes for the click, the placed block first, or `None`.
    pub fn predict(&self) -> Option<Writes> {
        let name = self.item;
        self.table.first_state_of(name)?;
        if name.ends_with("_slab") {
            return self.finish(self.slab()?);
        }
        let clicked = self.data(self.clicked);
        if clicked.is_replaceable() {
            return None;
        }
        let pos = self.clicked.relative(self.face);
        if !self.data(pos).is_air() {
            return None;
        }
        let writes = if name.ends_with("_stairs") {
            vec![(pos, self.stairs(pos)?)]
        } else if name.ends_with("_door") {
            self.door(pos)?
        } else if name.ends_with("_bed") {
            self.bed(pos)?
        } else if name.ends_with("_fence") {
            vec![(pos, self.fence(pos)?)]
        } else if name.ends_with("_pane") || name == "iron_bars" || name.ends_with("_bars") {
            vec![(pos, self.pane(pos)?)]
        } else if name == "chest" || name == "trapped_chest" || name.ends_with("copper_chest") {
            self.chest(pos)?
        } else if name.ends_with("_sign") && !name.ends_with("hanging_sign") {
            vec![(pos, self.sign(pos)?)]
        } else if name.ends_with("_button") || name == "lever" {
            vec![(pos, self.face_attached(pos)?)]
        } else if self.is_pillar() {
            vec![(pos, self.pillar()?)]
        } else {
            return None;
        };
        self.finish(writes)
    }

    /// Vanilla `BlockItem.canPlace`'s entity check, approximated by the
    /// player's box against a full cube.
    fn finish(&self, writes: Writes) -> Option<Writes> {
        for &(pos, state) in &writes {
            if self.table.block_state_data(state).has_collision()
                && Aabb::block(pos.x, pos.y, pos.z).intersects(&self.player)
            {
                return None;
            }
        }
        Some(writes)
    }

    // -- stairs --

    /// Vanilla `StairBlock.getStateForPlacement`.
    fn stairs(&self, pos: BlockPos) -> Option<BlockState> {
        let facing = horizontal_direction(self.look);
        let half = if self.face != Direction::Down
            && (self.face == Direction::Up || self.location.y - f64::from(pos.y) <= 0.5)
        {
            "bottom"
        } else {
            "top"
        };
        let shape = self.stairs_shape(pos, facing, half);
        self.make(
            self.item,
            &[("facing", facing.name()), ("half", half), ("shape", shape)],
        )
    }

    /// Vanilla `StairBlock.getStairsShape`.
    fn stairs_shape(&self, pos: BlockPos, facing: Direction, half: &str) -> &'static str {
        let stair_at = |p: BlockPos| {
            let data = self.data(p);
            (data.id().ends_with("_stairs") && data.properties().get("half") == Some(half))
                .then(|| self.facing_at(p))
                .flatten()
        };
        // `canTakeShape`: the neighbour on that side isn't a same-way stair.
        let can_take = |side: Direction| {
            let p = pos.relative(side);
            let data = self.data(p);
            !(data.id().ends_with("_stairs")
                && self.facing_at(p) == Some(facing)
                && data.properties().get("half") == Some(half))
        };
        if let Some(front) = stair_at(pos.relative(facing))
            && front.axis() != facing.axis()
            && can_take(front.opposite())
        {
            return if front == facing.counter_clockwise() {
                "outer_left"
            } else {
                "outer_right"
            };
        }
        if let Some(back) = stair_at(pos.relative(facing.opposite()))
            && back.axis() != facing.axis()
            && can_take(back)
        {
            return if back == facing.counter_clockwise() {
                "inner_left"
            } else {
                "inner_right"
            };
        }
        "straight"
    }

    // -- slabs --

    /// Vanilla `SlabBlock.getStateForPlacement` with `canBeReplaced`.
    fn slab(&self) -> Option<Writes> {
        let name = self.item;
        let clicked = self.data(self.clicked);
        let rel = self.clicked.relative(self.face);
        let upper = self.location.y - f64::from(self.clicked.y) > 0.5;
        let horizontal = self.face.is_horizontal();
        let double = |pos| Some(vec![(pos, self.make(name, &[("type", "double")])?)]);
        if clicked.id() == name {
            let merges = match clicked.properties().get("type")? {
                "bottom" => self.face == Direction::Up || (upper && horizontal),
                "top" => self.face == Direction::Down || (!upper && horizontal),
                _ => false,
            };
            if merges {
                return double(self.clicked);
            }
        } else if clicked.is_replaceable() {
            return None;
        }
        let target = self.data(rel);
        if target.id() == name {
            return (target.properties().get("type")? != "double")
                .then(|| double(rel))
                .flatten();
        }
        if !target.is_air() {
            return None;
        }
        let top = self.face == Direction::Down
            || (self.face != Direction::Up && self.location.y - f64::from(rel.y) > 0.5);
        Some(vec![(
            rel,
            self.make(name, &[("type", if top { "top" } else { "bottom" })])?,
        )])
    }

    // -- pillars --

    fn is_pillar(&self) -> bool {
        self.table.first_state_of(self.item).is_some_and(|first| {
            let data = self.table.block_state_data(first);
            data.properties().get("axis").is_some()
                && ["x", "y", "z"]
                    .iter()
                    .all(|a| self.table.with_property(first, "axis", a).is_some())
        })
    }

    /// Vanilla `RotatedPillarBlock.getStateForPlacement`.
    fn pillar(&self) -> Option<BlockState> {
        let axis = ["x", "y", "z"][self.face.axis()];
        self.make(self.item, &[("axis", axis)])
    }

    // -- doors --

    /// Vanilla `DoorBlock.getStateForPlacement` and `DoorBlock.setPlacedBy`.
    fn door(&self, pos: BlockPos) -> Option<Writes> {
        let above = pos.relative(Direction::Up);
        let above_data = self.data(above);
        if !(above_data.is_air() || above_data.is_replaceable()) {
            return None;
        }
        // `canSurvive`: the lower half needs a full top face under it.
        if !self.sturdy(pos.relative(Direction::Down), Direction::Up)? {
            return None;
        }
        if self.may_be_powered(pos) || self.may_be_powered(above) {
            return None;
        }
        let facing = horizontal_direction(self.look);
        let hinge = self.hinge(pos, facing)?;
        let lower = self.make(
            self.item,
            &[
                ("facing", facing.name()),
                ("half", "lower"),
                ("hinge", hinge),
                ("open", "false"),
                ("powered", "false"),
            ],
        )?;
        let upper = self.table.with_property(lower, "half", "upper")?;
        Some(vec![(pos, lower), (above, upper)])
    }

    /// Whether `hasNeighborSignal(pos)` could hold: a neighbour that gives a
    /// signal, or a solid one beside such a block. Conservative.
    fn may_be_powered(&self, pos: BlockPos) -> bool {
        let source = |data: &BlockStateData| {
            let id = data.id();
            [
                "redstone",
                "lever",
                "button",
                "plate",
                "repeater",
                "comparator",
                "observer",
                "target",
                "detector",
                "tripwire",
                "lightning_rod",
                "sculk",
                "trapped_chest",
                "lectern",
                "daylight",
                "torch",
                "crafter",
                "piston",
                "rail",
                "note",
            ]
            .iter()
            .any(|s| id.contains(s))
        };
        for side in Direction::VALUES {
            let near = pos.relative(side);
            let data = self.data(near);
            if source(data) {
                return true;
            }
            if data.has_collision() {
                for far in Direction::VALUES {
                    if source(self.data(near.relative(far))) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Vanilla `DoorBlock.getHinge`.
    fn hinge(&self, pos: BlockPos, facing: Direction) -> Option<&'static str> {
        let above = pos.relative(Direction::Up);
        let left = facing.counter_clockwise();
        let right = clockwise(facing);
        let full = |p: BlockPos| self.full_block(p);
        let weight =
            |p: BlockPos, sign: i32| -> Option<i32> { Some(if full(p)? { sign } else { 0 }) };
        let left_pos = pos.relative(left);
        let right_pos = pos.relative(right);
        let i = weight(left_pos, -1)?
            + weight(above.relative(left), -1)?
            + weight(right_pos, 1)?
            + weight(above.relative(right), 1)?;
        let is_lower_door = |p: BlockPos| {
            let data = self.data(p);
            data.id() == self.item && data.properties().get("half") == Some("lower")
        };
        let left_door = is_lower_door(left_pos);
        let right_door = is_lower_door(right_pos);
        if (!left_door || right_door) && i <= 0 {
            if (!right_door || left_door) && i >= 0 {
                let [step_x, _, step_z] = facing.offset();
                let dx = self.location.x - f64::from(pos.x);
                let dz = self.location.z - f64::from(pos.z);
                let right_hinge = (step_x < 0 && dz < 0.5)
                    || (step_x > 0 && dz > 0.5)
                    || (step_z < 0 && dx > 0.5)
                    || (step_z > 0 && dx < 0.5);
                Some(if right_hinge { "right" } else { "left" })
            } else {
                Some("left")
            }
        } else {
            Some("right")
        }
    }

    // -- beds --

    /// Vanilla `BedBlock.getStateForPlacement` and `BedItem.placeBlock`.
    fn bed(&self, pos: BlockPos) -> Option<Writes> {
        let facing = horizontal_direction(self.look);
        let head = pos.relative(facing);
        if !self.data(head).is_air() {
            return None;
        }
        let foot = self.make(
            self.item,
            &[
                ("facing", facing.name()),
                ("occupied", "false"),
                ("part", "foot"),
            ],
        )?;
        let head_state = self.table.with_property(foot, "part", "head")?;
        Some(vec![(pos, foot), (head, head_state)])
    }

    // -- fences and panes --

    /// Vanilla `FenceBlock.getStateForPlacement`.
    fn fence(&self, pos: BlockPos) -> Option<BlockState> {
        // Without the server's tags the fence families are unknown.
        if !self.tags.contains("minecraft:fences", self.item) {
            return None;
        }
        let wooden = self.tags.contains("minecraft:wooden_fences", self.item);
        let mut props = Vec::new();
        for side in HORIZONTAL {
            let near = pos.relative(side);
            let data = self.data(near);
            let id = data.id();
            let same_fence = self.tags.contains("minecraft:fences", id)
                && self.tags.contains("minecraft:wooden_fences", id) == wooden;
            let gate = id.ends_with("_fence_gate")
                && self
                    .facing_at(near)
                    .is_some_and(|f| f.axis() == clockwise(side.opposite()).axis());
            let connects = (!self.connection_exception(data)
                && data.is_full_face_sturdy(side.opposite())?)
                || same_fence
                || gate;
            props.push((side.name(), if connects { "true" } else { "false" }));
        }
        self.make(self.item, &props)
    }

    /// Vanilla `IronBarsBlock.getStateForPlacement`.
    fn pane(&self, pos: BlockPos) -> Option<BlockState> {
        if !self.tags.contains("minecraft:walls", "cobblestone_wall") {
            return None;
        }
        let mut props = Vec::new();
        for side in HORIZONTAL {
            let data = self.data(pos.relative(side));
            let id = data.id();
            let attaches = (!self.connection_exception(data)
                && data.is_full_face_sturdy(side.opposite())?)
                || id.ends_with("_pane")
                || id == "iron_bars"
                || id.ends_with("_bars")
                || self.tags.contains("minecraft:walls", id);
            props.push((side.name(), if attaches { "true" } else { "false" }));
        }
        self.make(self.item, &props)
    }

    // -- chests --

    /// Vanilla `ChestBlock.getStateForPlacement`, plus the partner chest's
    /// `updateShape`.
    fn chest(&self, pos: BlockPos) -> Option<Writes> {
        let partner_facing = |side: Direction| {
            let near = pos.relative(side);
            (self.data(near).id() == self.item && self.prop(near, "type") == Some("single"))
                .then(|| self.facing_at(near))
                .flatten()
        };
        let mut facing = horizontal_direction(self.look).opposite();
        let mut kind = "single";
        if self.face.is_horizontal()
            && self.sneaking
            && let Some(neighbour) = partner_facing(self.face.opposite())
            && neighbour.axis() != self.face.axis()
        {
            facing = neighbour;
            kind = if neighbour.counter_clockwise() == self.face.opposite() {
                "right"
            } else {
                "left"
            };
        }
        if kind == "single" && !self.sneaking {
            if partner_facing(clockwise(facing)) == Some(facing) {
                kind = "left";
            } else if partner_facing(facing.counter_clockwise()) == Some(facing) {
                kind = "right";
            }
        }
        let state = self.make(self.item, &[("facing", facing.name()), ("type", kind)])?;
        let mut writes = vec![(pos, state)];
        if kind != "single" {
            let connected = if kind == "left" {
                clockwise(facing)
            } else {
                facing.counter_clockwise()
            };
            let partner_pos = pos.relative(connected);
            let partner = (self.block_at)(partner_pos);
            let other = if kind == "left" { "right" } else { "left" };
            writes.push((
                partner_pos,
                self.table.with_property(partner, "type", other)?,
            ));
        }
        Some(writes)
    }

    // -- signs --

    /// Vanilla `StandingAndWallBlockItem.getPlacementState` for a sign.
    fn sign(&self, pos: BlockPos) -> Option<BlockState> {
        let wall_name = format!("{}_wall_sign", self.item.strip_suffix("_sign")?);
        let directions = nearest_looking_directions(self.look, self.face);
        let solid = |p: BlockPos| self.data(p).legacy_solid();
        // `WallSignBlock.getStateForPlacement`: the first horizontal
        // direction whose back is solid.
        let wall = directions
            .iter()
            .filter(|d| d.is_horizontal())
            .find(|d| solid(pos.relative(**d)))
            .and_then(|d| self.make(&wall_name, &[("facing", d.opposite().name())]));
        for direction in directions {
            match direction {
                Direction::Up => {}
                Direction::Down => {
                    if solid(pos.relative(Direction::Down)) {
                        let segment = (f64::from((self.look.y_rot_deg() + 180.0) * 16.0 / 360.0)
                            + 0.5)
                            .floor() as i32
                            & 15;
                        return self.make(self.item, &[("rotation", &segment.to_string())]);
                    }
                }
                _ if wall.is_some() => return wall,
                _ => {}
            }
        }
        None
    }

    // -- buttons and levers --

    /// Vanilla `FaceAttachedHorizontalDirectionalBlock.getStateForPlacement`.
    fn face_attached(&self, pos: BlockPos) -> Option<BlockState> {
        for direction in nearest_looking_directions(self.look, self.face) {
            let (face, facing, behind) = if direction.axis() == 1 {
                (
                    if direction == Direction::Up {
                        "ceiling"
                    } else {
                        "floor"
                    },
                    horizontal_direction(self.look),
                    direction,
                )
            } else {
                ("wall", direction.opposite(), direction)
            };
            // `canAttach`: the block behind has a full face toward this one.
            if self.sturdy(pos.relative(behind), behind.opposite())? {
                return self.make(
                    self.item,
                    &[
                        ("face", face),
                        ("facing", facing.name()),
                        ("powered", "false"),
                    ],
                );
            }
        }
        None
    }
}

/// Blocks whose own use takes the click when not sneaking, so no placement
/// follows it (anything not named here can still pass).
pub(super) fn has_block_use(id: &str) -> bool {
    [
        "button",
        "lever",
        "door",
        "gate",
        "chest",
        "barrel",
        "furnace",
        "smoker",
        "anvil",
        "_bed",
        "note_block",
        "jukebox",
        "cake",
        "candle",
        "bell",
        "sign",
        "repeater",
        "comparator",
        "daylight",
        "cauldron",
        "composter",
        "respawn_anchor",
        "lectern",
        "flower_pot",
        "decorated_pot",
        "crafter",
        "hopper",
        "dropper",
        "dispenser",
        "brewing",
        "shulker",
        "loom",
        "table",
        "grindstone",
        "stonecutter",
        "beacon",
        "command_block",
        "structure_block",
        "jigsaw",
        "vault",
        "trial_spawner",
        "spawner",
        "bookshelf",
        "sweet_berry",
        "cave_vines",
        "glow_berries",
        "pumpkin",
        "campfire",
        "tnt",
        "redstone_ore",
        "target",
        "end_portal_frame",
        "dragon_egg",
        "powder_snow",
        "cocoa",
        "lightning_rod",
        "sniffer",
        "frogspawn",
        "trapdoor",
        "copper_bulb",
        "shelf",
    ]
    .iter()
    .any(|part| id.contains(part))
}

impl InteractionState {
    /// Predicts a multi-state placement of the held block item on `hit`.
    /// True when it did, with the place sound, which ends the click as a
    /// swung success.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn predict_state_placement(
        &mut self,
        world: &PlaceWorld,
        audio: &AudioEngine,
        hit: BlockHitResult,
        item: &str,
        sneaking: bool,
        block_use_skipped: bool,
        look: LookDirection,
        player_pos: DVec3,
        dirty_chunks: &mut Vec<BlockPos>,
    ) -> bool {
        let chunks = world.chunks;
        if !block_use_skipped && has_block_use(world.block_id(hit.block_pos)) {
            return false;
        }
        let block_at = |p: BlockPos| chunks.get_block_state(p.x, p.y, p.z);
        let click = Click {
            table: world.table,
            tags: world.block_tags,
            block_at: &block_at,
            clicked: hit.block_pos,
            face: hit.face,
            location: hit.hit_point,
            look,
            sneaking,
            player: world.player_aabb,
            item,
        };
        let Some(writes) = click.predict() else {
            return false;
        };
        let (placed_pos, placed) = writes[0];
        for (pos, state) in writes {
            self.predict_replace(world.table, pos, state, chunks, player_pos, dirty_chunks);
        }
        let sounds = block_sounds_for_id(world.table, world.table.block_state_data(placed).id());
        play_placed_or_broken(audio, &sounds.place_event, sounds, placed_pos);
        true
    }

    /// An axe's strip, a shovel's path and a flint and steel's fire, on the
    /// clicked block. `None` leaves the click to the rest of the item's use.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tool_use_on(
        &mut self,
        world: &PlaceWorld,
        audio: &AudioEngine,
        hit: BlockHitResult,
        stack: &ItemStackData,
        item: &str,
        blocking_intent: bool,
        player_pos: DVec3,
        dirty_chunks: &mut Vec<BlockPos>,
    ) -> Option<UseResult> {
        let chunks = world.chunks;
        let table = world.table;
        let at = |p: BlockPos| table.block_state_data(chunks.get_block_state(p.x, p.y, p.z));
        let (pos, state, sound, pitch) = if item == "flint_and_steel" {
            let fire_pos = hit.block_pos.relative(hit.face);
            (
                fire_pos,
                fire_state(world, hit)?,
                "item.flintandsteel.use",
                fastrand::f32() * 0.4 + 0.8,
            )
        } else if blocking_intent {
            return None;
        } else if item.ends_with("_axe") && has_default_transformer(stack, ItemKind::WoodenAxe) {
            let target = at(hit.block_pos);
            let stripped = format!("stripped_{}", target.id());
            let first = table.first_state_of(&stripped)?;
            let axis = target.properties().get("axis")?;
            (
                hit.block_pos,
                table.with_property(first, "axis", axis)?,
                "item.axe.strip",
                1.0,
            )
        } else if item.ends_with("_shovel")
            && has_default_transformer(stack, ItemKind::WoodenShovel)
        {
            let target = at(hit.block_pos);
            let above = at(hit.block_pos.relative(Direction::Up));
            if hit.face == Direction::Down
                || !above.is_air()
                || !world
                    .block_tags
                    .contains("minecraft:turns_into_dirt_path", target.id())
            {
                return None;
            }
            (
                hit.block_pos,
                table.first_state_of("dirt_path")?,
                "item.shovel.flatten",
                1.0,
            )
        } else {
            return None;
        };
        self.predict_replace(table, pos, state, chunks, player_pos, dirty_chunks);
        play_block_sound(audio, sound, pos, 1.0, pitch);
        Some(UseResult::Success { swing: true })
    }

    /// Vanilla `BucketItem.use` for a water or lava bucket aimed at a block:
    /// waterlogging the clicked block, or a source block beside it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn predict_bucket(
        &mut self,
        world: &PlaceWorld,
        audio: &AudioEngine,
        kind: ItemKind,
        player_pos: DVec3,
        dirty_chunks: &mut Vec<BlockPos>,
    ) {
        let water = match kind {
            ItemKind::WaterBucket => true,
            ItemKind::LavaBucket => false,
            _ => return,
        };
        let Some(HitResult::Block(hit)) = self.target else {
            return;
        };
        // The nether evaporates water instead.
        if water && self.ultra_warm {
            return;
        }
        let chunks = world.chunks;
        let table = world.table;
        let at = |p: BlockPos| table.block_state_data(chunks.get_block_state(p.x, p.y, p.z));
        let waterlog = |pos: BlockPos| {
            let data = at(pos);
            let free = data.properties().get("waterlogged") == Some("false")
                && data.properties().get("type") != Some("double");
            (water && free)
                .then(|| {
                    table.with_property(
                        chunks.get_block_state(pos.x, pos.y, pos.z),
                        "waterlogged",
                        "true",
                    )
                })
                .flatten()
        };
        let (pos, state) = if let Some(state) = waterlog(hit.block_pos) {
            (hit.block_pos, state)
        } else {
            let pos = hit.block_pos.relative(hit.face);
            let data = at(pos);
            if let Some(state) = waterlog(pos) {
                (pos, state)
            } else if data.is_air() || data.is_replaceable() {
                let name = if water { "water" } else { "lava" };
                let Some(state) = table.state_with(name, &[("level", "0")]) else {
                    return;
                };
                (pos, state)
            } else {
                return;
            }
        };
        self.predict_replace(table, pos, state, chunks, player_pos, dirty_chunks);
        let sound = if water {
            "item.bucket.empty"
        } else {
            "item.bucket.empty_lava"
        };
        play_block_sound(audio, sound, pos, 1.0, 1.0);
    }
}

/// Whether `stack` carries the block transformer its item kind comes with:
/// the registry's default component of a wooden tool, as `transforms_as_hoe`
/// tells the hoes.
fn has_default_transformer(stack: &ItemStackData, wooden: ItemKind) -> bool {
    let kind = DataComponentKind::BlockTransformer;
    let default = pomme_item::defaults::get(wooden, kind);
    default.is_some() && stack.component_bytes(kind) == default
}

/// `FlintAndSteelItem.useOn` onto a free cell: the fire state it places.
fn fire_state(world: &PlaceWorld, hit: BlockHitResult) -> Option<BlockState> {
    let table = world.table;
    let chunks: &ChunkStore = world.chunks;
    let at = |p: BlockPos| table.block_state_data(chunks.get_block_state(p.x, p.y, p.z));
    let clicked = at(hit.block_pos).id();
    // A lightable block, or a block whose own use takes the flint.
    if clicked.contains("campfire") || clicked.contains("candle") || clicked == "tnt" {
        return None;
    }
    let fire_pos = hit.block_pos.relative(hit.face);
    if !at(fire_pos).is_air() {
        return None;
    }
    let below = at(fire_pos.relative(Direction::Down));
    // `FireBlock.getStateForPlacement` reads which neighbours burn; only the
    // plain case, a full top face underneath, is certain.
    if !below.is_full_face_sturdy(Direction::Up)? {
        return None;
    }
    // A nether portal frame lights as a portal instead.
    if Direction::VALUES
        .iter()
        .any(|d| at(fire_pos.relative(*d)).id() == "obsidian")
    {
        return None;
    }
    if world
        .block_tags
        .contains("minecraft:soul_fire_base_blocks", below.id())
    {
        return table.first_state_of("soul_fire");
    }
    table.state_with(
        "fire",
        &[
            ("age", "0"),
            ("north", "false"),
            ("east", "false"),
            ("south", "false"),
            ("west", "false"),
            ("up", "false"),
        ],
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::world::block::block_tags_for_test;

    struct World {
        table: BlockStateTable,
        blocks: HashMap<(i32, i32, i32), BlockState>,
    }

    impl World {
        fn new() -> Self {
            Self {
                table: BlockStateTable::native(),
                blocks: HashMap::new(),
            }
        }

        fn set(&mut self, [x, y, z]: [i32; 3], name: &str, props: &[(&str, &str)]) {
            let state = self.table.state_with(name, props).expect(name);
            self.blocks.insert((x, y, z), state);
        }

        fn floor(&mut self) {
            for x in -4..=4 {
                for z in -4..=4 {
                    self.set([x, 63, z], "stone", &[]);
                }
            }
        }

        fn get(&self, pos: BlockPos) -> BlockState {
            self.blocks
                .get(&(pos.x, pos.y, pos.z))
                .copied()
                .unwrap_or(BlockState::AIR)
        }

        /// The placed blocks as `name[sorted props]`, for the click.
        #[allow(clippy::too_many_arguments)]
        fn place(
            &self,
            item: &str,
            clicked: [i32; 3],
            face: Direction,
            frac: [f64; 3],
            yaw: f32,
            sneaking: bool,
        ) -> Option<Vec<(BlockPos, String)>> {
            let lookup = |p: BlockPos| self.get(p);
            let clicked = BlockPos::new(clicked[0], clicked[1], clicked[2]);
            let tags = fence_tags();
            let click = Click {
                table: self.table,
                tags,
                block_at: &lookup,
                clicked,
                face,
                location: DVec3::new(
                    f64::from(clicked.x) + frac[0],
                    f64::from(clicked.y) + frac[1],
                    f64::from(clicked.z) + frac[2],
                ),
                look: LookDirection::new(yaw, 0.0),
                sneaking,
                player: Aabb::block(100, 100, 100),
                item,
            };
            let writes = click.predict()?;
            Some(
                writes
                    .into_iter()
                    .map(|(pos, state)| (pos, describe(self.table, state)))
                    .collect(),
            )
        }
    }

    fn fence_tags() -> &'static BlockTags {
        static TAGS: std::sync::LazyLock<BlockTags> = std::sync::LazyLock::new(|| {
            block_tags_for_test(
                BlockStateTable::native(),
                &[
                    (
                        "fences",
                        &["oak_fence", "spruce_fence", "nether_brick_fence"][..],
                    ),
                    ("wooden_fences", &["oak_fence", "spruce_fence"][..]),
                    ("walls", &["cobblestone_wall"][..]),
                ],
            )
        });
        &TAGS
    }

    fn describe(table: BlockStateTable, state: BlockState) -> String {
        let data = table.block_state_data(state);
        let mut props: Vec<_> = data
            .properties()
            .entries()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        props.sort();
        format!("{}[{}]", data.id(), props.join(","))
    }

    fn one(placed: Option<Vec<(BlockPos, String)>>) -> String {
        let placed = placed.expect("a prediction");
        assert_eq!(placed.len(), 1, "{placed:?}");
        placed[0].1.clone()
    }

    #[test]
    fn stairs_take_facing_and_half_from_look_and_hit() {
        let mut w = World::new();
        w.floor();
        // Yaw 0 faces south; clicking the floor's top is a bottom half.
        assert_eq!(
            one(w.place(
                "oak_stairs",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "oak_stairs[facing=south,half=bottom,shape=straight,waterlogged=false]"
        );
        // Yaw 90 faces west.
        assert_eq!(
            one(w.place(
                "oak_stairs",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                90.0,
                false
            )),
            "oak_stairs[facing=west,half=bottom,shape=straight,waterlogged=false]"
        );
        // The ceiling's underside, and the upper half of a wall, are top
        // halves.
        w.set([0, 65, 0], "stone", &[]);
        assert!(
            one(w.place(
                "oak_stairs",
                [0, 65, 0],
                Direction::Down,
                [0.5, 0.0, 0.5],
                180.0,
                false
            ))
            .contains("half=top,")
        );
        w.set([2, 64, 0], "stone", &[]);
        assert!(
            one(w.place(
                "oak_stairs",
                [2, 64, 0],
                Direction::East,
                [1.0, 0.8, 0.5],
                270.0,
                false
            ))
            .contains("half=top,")
        );
        assert!(
            one(w.place(
                "oak_stairs",
                [2, 64, 0],
                Direction::East,
                [1.0, 0.2, 0.5],
                270.0,
                false
            ))
            .contains("half=bottom,")
        );
    }

    #[test]
    fn stairs_shape_follows_the_neighbours() {
        let mut w = World::new();
        w.floor();
        // A stair facing east in front of a south-facing one makes an outer
        // corner, outer left as it faces the new stair's counter-clockwise
        // side.
        w.set(
            [0, 64, 1],
            "oak_stairs",
            &[
                ("facing", "east"),
                ("half", "bottom"),
                ("shape", "straight"),
            ],
        );
        assert_eq!(
            one(w.place(
                "oak_stairs",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "oak_stairs[facing=south,half=bottom,shape=outer_left,waterlogged=false]"
        );
        // The same stair behind the new one makes an inner corner.
        let mut w = World::new();
        w.floor();
        w.set(
            [0, 64, -1],
            "oak_stairs",
            &[
                ("facing", "west"),
                ("half", "bottom"),
                ("shape", "straight"),
            ],
        );
        assert_eq!(
            one(w.place(
                "oak_stairs",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "oak_stairs[facing=south,half=bottom,shape=inner_right,waterlogged=false]"
        );
        // A neighbour of the other half doesn't count.
        let mut w = World::new();
        w.floor();
        w.set(
            [0, 64, 1],
            "oak_stairs",
            &[("facing", "east"), ("half", "top"), ("shape", "straight")],
        );
        assert!(
            one(w.place(
                "oak_stairs",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            ))
            .contains("shape=straight")
        );
    }

    #[test]
    fn slabs_pick_a_half_and_merge() {
        let mut w = World::new();
        w.floor();
        assert_eq!(
            one(w.place(
                "stone_slab",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "stone_slab[type=bottom,waterlogged=false]"
        );
        // The upper half of a wall's face is the top half.
        w.set([2, 64, 0], "stone", &[]);
        assert_eq!(
            one(w.place(
                "stone_slab",
                [2, 64, 0],
                Direction::East,
                [1.0, 0.9, 0.5],
                0.0,
                false
            )),
            "stone_slab[type=top,waterlogged=false]"
        );
        // Clicking the top of a bottom slab fills it.
        w.set([0, 64, 0], "stone_slab", &[("type", "bottom")]);
        let merged = w.place(
            "stone_slab",
            [0, 64, 0],
            Direction::Up,
            [0.5, 0.5, 0.5],
            0.0,
            false,
        );
        assert_eq!(
            merged.expect("merge"),
            vec![(
                BlockPos::new(0, 64, 0),
                "stone_slab[type=double,waterlogged=false]".to_owned()
            )]
        );
        // A bottom slab's side below its half-height places beside it.
        let beside = w
            .place(
                "stone_slab",
                [0, 64, 0],
                Direction::East,
                [1.0, 0.25, 0.5],
                0.0,
                false,
            )
            .expect("beside");
        assert_eq!(beside[0].0, BlockPos::new(1, 64, 0));
        // A different slab doesn't merge.
        assert!(
            w.place(
                "oak_slab",
                [0, 64, 0],
                Direction::Up,
                [0.5, 0.5, 0.5],
                0.0,
                false
            )
            .is_some_and(|p| p[0].0 == BlockPos::new(0, 65, 0))
        );
        // A double slab is never replaced.
        w.set([0, 64, 0], "stone_slab", &[("type", "double")]);
        assert!(
            w.place(
                "stone_slab",
                [0, 64, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )
            .is_some_and(|p| p[0].0 == BlockPos::new(0, 65, 0))
        );
    }

    #[test]
    fn slab_placed_into_an_adjacent_half_slab_doubles_it() {
        let mut w = World::new();
        w.floor();
        w.set([1, 64, 0], "stone_slab", &[("type", "bottom")]);
        // Clicking the ground beside it: the cell is the half slab's.
        let placed = w
            .place(
                "stone_slab",
                [1, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false,
            )
            .expect("merge");
        assert_eq!(
            placed,
            vec![(
                BlockPos::new(1, 64, 0),
                "stone_slab[type=double,waterlogged=false]".to_owned()
            )]
        );
    }

    #[test]
    fn pillars_take_the_clicked_axis() {
        let mut w = World::new();
        w.floor();
        w.set([2, 64, 0], "stone", &[]);
        assert_eq!(
            one(w.place(
                "oak_log",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "oak_log[axis=y]"
        );
        assert_eq!(
            one(w.place(
                "oak_log",
                [2, 64, 0],
                Direction::East,
                [1.0, 0.5, 0.5],
                0.0,
                false
            )),
            "oak_log[axis=x]"
        );
        assert_eq!(
            one(w.place(
                "hay_block",
                [2, 64, 0],
                Direction::North,
                [0.5, 0.5, 0.0],
                0.0,
                false
            )),
            "hay_block[axis=z]"
        );
        assert_eq!(
            one(w.place(
                "quartz_pillar",
                [2, 64, 0],
                Direction::South,
                [0.5, 0.5, 1.0],
                0.0,
                false
            )),
            "quartz_pillar[axis=z]"
        );
        // Not a pillar, nor a placeable multi-state block.
        assert!(
            w.place(
                "redstone_lamp",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )
            .is_none()
        );
    }

    #[test]
    fn doors_place_both_halves_and_pick_a_hinge() {
        let mut w = World::new();
        w.floor();
        // Facing south, clicked on the west half of the cell: the hinge is
        // on the player's right-hand... vanilla: step z > 0 and dx < 0.5.
        let placed = w
            .place(
                "oak_door",
                [0, 63, 0],
                Direction::Up,
                [0.25, 1.0, 0.5],
                0.0,
                false,
            )
            .expect("door");
        assert_eq!(
            placed[0].1,
            "oak_door[facing=south,half=lower,hinge=right,open=false,powered=false]"
        );
        assert_eq!(
            placed[1],
            (
                BlockPos::new(0, 65, 0),
                "oak_door[facing=south,half=upper,hinge=right,open=false,powered=false]".to_owned()
            )
        );
        assert_eq!(placed[0].0, BlockPos::new(0, 64, 0));
        let left = one_lower(&w, [0.75, 1.0, 0.5]);
        assert!(left.contains("hinge=left"), "{left}");
        // A full block on the left pushes the hinge left; on the right, right.
        let mut walled = World::new();
        walled.floor();
        walled.set([1, 64, 0], "stone", &[]); // facing south: east is the left.
        let hinge = one_lower(&walled, [0.25, 1.0, 0.5]);
        assert!(hinge.contains("hinge=left"), "{hinge}");
        // No door on a cell with no room above.
        let mut low = World::new();
        low.floor();
        low.set([0, 65, 0], "stone", &[]);
        assert!(
            low.place(
                "oak_door",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )
            .is_none()
        );
        // Nor beside redstone, whose power would open it.
        let mut powered = World::new();
        powered.floor();
        powered.set([1, 64, 0], "redstone_block", &[]);
        assert!(
            powered
                .place(
                    "oak_door",
                    [0, 63, 0],
                    Direction::Up,
                    [0.5, 1.0, 0.5],
                    0.0,
                    false
                )
                .is_none()
        );
    }

    fn one_lower(w: &World, frac: [f64; 3]) -> String {
        w.place("oak_door", [0, 63, 0], Direction::Up, frac, 0.0, false)
            .expect("door")[0]
            .1
            .clone()
    }

    #[test]
    fn beds_place_foot_and_head() {
        let mut w = World::new();
        w.floor();
        // Facing south: the head is one cell south.
        let placed = w
            .place(
                "red_bed",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false,
            )
            .expect("bed");
        assert_eq!(
            placed,
            vec![
                (
                    BlockPos::new(0, 64, 0),
                    "red_bed[facing=south,occupied=false,part=foot]".to_owned()
                ),
                (
                    BlockPos::new(0, 64, 1),
                    "red_bed[facing=south,occupied=false,part=head]".to_owned()
                ),
            ]
        );
        w.set([0, 64, 1], "stone", &[]);
        assert!(
            w.place(
                "red_bed",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )
            .is_none()
        );
    }

    #[test]
    fn fences_and_panes_connect_to_solid_sides() {
        let mut w = World::new();
        w.floor();
        w.set([1, 64, 0], "stone", &[]);
        w.set([0, 64, -1], "oak_fence", &[]);
        assert_eq!(
            one(w.place(
                "oak_fence",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "oak_fence[east=true,north=true,south=false,waterlogged=false,west=false]"
        );
        // A nether brick fence doesn't join a wooden one.
        assert_eq!(
            one(w.place(
                "nether_brick_fence",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "nether_brick_fence[east=true,north=false,south=false,waterlogged=false,west=false]"
        );
        // Leaves are an exception even though they are blocks.
        w.set([-1, 64, 0], "oak_leaves", &[]);
        assert!(
            one(w.place(
                "oak_fence",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            ))
            .contains("west=false")
        );
        assert_eq!(
            one(w.place(
                "glass_pane",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "glass_pane[east=true,north=false,south=false,waterlogged=false,west=false]"
        );
        w.set([0, 64, 1], "glass_pane", &[]);
        assert!(
            one(w.place(
                "glass_pane",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            ))
            .contains("south=true")
        );
    }

    #[test]
    fn chests_pair_with_a_neighbour() {
        let mut w = World::new();
        w.floor();
        // Yaw 0 faces south, so the chest faces north.
        assert_eq!(
            one(w.place(
                "chest",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "chest[facing=north,type=single,waterlogged=false]"
        );
        // A single chest to the player's... facing north, a chest to the east
        // (clockwise of north) makes the new one the left half.
        w.set(
            [1, 64, 0],
            "chest",
            &[("facing", "north"), ("type", "single")],
        );
        let placed = w
            .place(
                "chest",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false,
            )
            .expect("double");
        assert_eq!(
            placed[0].1,
            "chest[facing=north,type=left,waterlogged=false]"
        );
        assert_eq!(placed[1].0, BlockPos::new(1, 64, 0));
        assert!(placed[1].1.contains("type=right"), "{placed:?}");
        // Sneaking joins only through a side click; on the floor it stays
        // single.
        assert_eq!(
            one(w.place(
                "chest",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                true
            )),
            "chest[facing=north,type=single,waterlogged=false]"
        );
        // A chest facing another way isn't a partner.
        let mut other = World::new();
        other.floor();
        other.set(
            [1, 64, 0],
            "chest",
            &[("facing", "east"), ("type", "single")],
        );
        assert!(
            one(other.place(
                "chest",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            ))
            .contains("type=single")
        );
    }

    #[test]
    fn signs_stand_or_hang_on_a_wall() {
        let mut w = World::new();
        w.floor();
        // Yaw 0 faces south, so the sign's front faces north: rotation 8.
        assert_eq!(
            one(w.place(
                "oak_sign",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "oak_sign[rotation=8,waterlogged=false]"
        );
        assert_eq!(
            one(w.place(
                "oak_sign",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                90.0,
                false
            )),
            "oak_sign[rotation=12,waterlogged=false]"
        );
        assert_eq!(
            one(w.place(
                "oak_sign",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                180.0,
                false
            )),
            "oak_sign[rotation=0,waterlogged=false]"
        );
        // On a wall's side: a wall sign facing away from the wall.
        w.set([2, 64, 0], "stone", &[]);
        assert_eq!(
            one(w.place(
                "oak_sign",
                [2, 64, 0],
                Direction::East,
                [1.0, 0.5, 0.5],
                270.0,
                false
            )),
            "oak_wall_sign[facing=east,waterlogged=false]"
        );
        // Nothing solid to hold it in a column of air.
        let empty = World::new();
        assert!(
            empty
                .place(
                    "oak_sign",
                    [0, 63, 0],
                    Direction::Up,
                    [0.5, 1.0, 0.5],
                    0.0,
                    false
                )
                .is_none()
        );
    }

    #[test]
    fn buttons_and_levers_attach_to_the_clicked_face() {
        let mut w = World::new();
        w.floor();
        w.set([2, 64, 0], "stone", &[]);
        assert_eq!(
            one(w.place(
                "lever",
                [0, 63, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )),
            "lever[face=floor,facing=south,powered=false]"
        );
        assert_eq!(
            one(w.place(
                "stone_button",
                [2, 64, 0],
                Direction::East,
                [1.0, 0.5, 0.5],
                270.0,
                false
            )),
            "stone_button[face=wall,facing=east,powered=false]"
        );
        w.set([0, 66, 0], "stone", &[]);
        assert_eq!(
            one(w.place(
                "oak_button",
                [0, 66, 0],
                Direction::Down,
                [0.5, 0.0, 0.5],
                180.0,
                false
            )),
            "oak_button[face=ceiling,facing=north,powered=false]"
        );
    }

    #[test]
    fn a_click_on_replaceable_or_occupied_ground_is_left_alone() {
        let mut w = World::new();
        w.floor();
        w.set([0, 64, 0], "short_grass", &[]);
        assert!(
            w.place(
                "oak_stairs",
                [0, 64, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )
            .is_none()
        );
        w.set([1, 64, 0], "stone", &[]);
        w.set([1, 65, 0], "stone", &[]);
        assert!(
            w.place(
                "oak_stairs",
                [1, 64, 0],
                Direction::Up,
                [0.5, 1.0, 0.5],
                0.0,
                false
            )
            .is_none()
        );
    }

    #[test]
    fn blocks_with_their_own_use_take_the_click() {
        for id in [
            "oak_door",
            "lever",
            "stone_button",
            "chest",
            "red_bed",
            "tnt",
        ] {
            assert!(has_block_use(id), "{id}");
        }
        for id in ["stone", "oak_planks", "oak_log", "dirt"] {
            assert!(!has_block_use(id), "{id}");
        }
    }

    #[test]
    fn yaw_faces_the_nearest_horizontal_direction() {
        let dir = |yaw| horizontal_direction(LookDirection::new(yaw, 0.0));
        assert_eq!(dir(0.0), Direction::South);
        assert_eq!(dir(44.0), Direction::South);
        assert_eq!(dir(46.0), Direction::West);
        assert_eq!(dir(180.0), Direction::North);
        assert_eq!(dir(-90.0), Direction::East);
        assert_eq!(dir(450.0), Direction::West);
    }
}
