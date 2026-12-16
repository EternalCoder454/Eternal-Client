//! Eternal: what the client keeps for the block entities it draws and
//! animates but never did: a placed skull's profile and animation, a bell's
//! shake, an enchanting table's book, a conduit's shape, and a campfire's
//! items. Vanilla ticks these on the client (`SkullBlockEntity.animation`,
//! `BellBlockEntity.clientTick`,
//! `EnchantingTableBlockEntity.bookAnimationTick`, `ConduitBlockEntity.
//! clientTick`); [`tick`] does the same, once a game tick, from state a block
//! entity carries ([`ClientState`]).

use eternal_core::util::mth_sin;
use eternal_world::position::BlockPos;
use glam::DVec3;
use pomme_item::ItemStackData;
use pomme_item::components::{Component, Profile};
use pomme_registry::builtin::BlockEntityKind;
use simdnbt::owned::NbtCompound;

use crate::net::item_codec::SessionNames;
use crate::net::registry_holder::RegistryHolder;
use crate::player::head_profile::HeadProfile;
use crate::world::block::BlockStateData;
use crate::world::block::block_registry::BlockRegistry;
use crate::world::chunk::ChunkStore;

/// Which block entity kinds the client draws here, from a block's name: the
/// blocks the server tells the client nothing of when one is placed, so a
/// kind is made for them as vanilla's client does (`synthesized_kind`).
pub fn client_drawn_kind(name: &str) -> Option<BlockEntityKind> {
    match name {
        "bell" => Some(BlockEntityKind::Bell),
        "lectern" => Some(BlockEntityKind::Lectern),
        "enchanting_table" => Some(BlockEntityKind::EnchantingTable),
        "conduit" => Some(BlockEntityKind::Conduit),
        "campfire" | "soul_campfire" => Some(BlockEntityKind::Campfire),
        name if skull_kind(name).is_some() => Some(BlockEntityKind::Skull),
        _ => None,
    }
}

pub use eternal_world::block::entity_kinds::skull_kind; // Eternal: in eternal-world

/// A placed skull's: whose head it is, and `SkullBlockEntity`'s animation.
#[derive(Clone, Debug, Default)]
pub struct SkullClient {
    pub profile: Option<HeadProfile>,
    /// `animationTickCount`.
    ticks: i32,
    /// `isAnimating`: set while the block is powered.
    animating: bool,
}

impl SkullClient {
    /// `SkullBlockEntity.getAnimation`.
    pub fn animation(&self, partial_tick: f32) -> f32 {
        if self.animating {
            self.ticks as f32 + partial_tick
        } else {
            self.ticks as f32
        }
    }

    /// Whether a frame needs the animation: it has run, or it runs now.
    pub fn moves(&self) -> bool {
        self.animating || self.ticks != 0
    }

    /// `SkullBlockEntity.animation` for the block's `powered`.
    fn tick(&mut self, powered: bool) {
        self.animating = powered;
        if powered {
            self.ticks += 1;
        }
    }
}

/// `BellBlockEntity`'s shake.
#[derive(Clone, Copy, Debug, Default)]
pub struct BellClient {
    ticks: i32,
    shaking: bool,
    /// `clickDirection`'s `get3DDataValue`.
    direction: u8,
}

impl BellClient {
    /// `triggerEvent`: block event 1, its data the direction rung from.
    pub fn trigger_event(&mut self, action_id: u8, data: u8) {
        if action_id == 1 {
            self.direction = data;
            self.ticks = 0;
            self.shaking = true;
        }
    }

    /// `BellBlockEntity.tick`'s shake.
    fn tick(&mut self) {
        if self.shaking {
            self.ticks += 1;
        }
        if self.ticks >= 50 {
            self.shaking = false;
            self.ticks = 0;
        }
    }

    /// The `BellRenderState`: its ticks with the partial tick, and the
    /// direction it shakes toward (north, south, east or west only draw a
    /// shake).
    pub fn render(&self, partial_tick: f32) -> Option<(f32, u8)> {
        self.shaking
            .then_some((self.ticks as f32 + partial_tick, self.direction))
    }
}

/// `EnchantingTableBlockEntity`'s book.
#[derive(Clone, Copy, Debug, Default)]
pub struct BookClient {
    pub time: i32,
    pub flip: f32,
    pub o_flip: f32,
    flip_t: f32,
    flip_a: f32,
    pub open: f32,
    pub o_open: f32,
    pub rot: f32,
    pub o_rot: f32,
    t_rot: f32,
}

fn wrap_pi(mut angle: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    while angle >= PI {
        angle -= TAU;
    }
    while angle < -PI {
        angle += TAU;
    }
    angle
}

impl BookClient {
    /// `EnchantingTableBlockEntity.bookAnimationTick`, with `player` the
    /// nearest one within three blocks, as an offset from the block's centre.
    fn tick(&mut self, player: Option<(f64, f64)>) {
        self.o_open = self.open;
        self.o_rot = self.rot;
        if let Some((dx, dz)) = player {
            self.t_rot = dz.atan2(dx) as f32;
            self.open += 0.1;
            if self.open < 0.5 || fastrand::i32(0..40) == 0 {
                loop {
                    let before = self.flip_t;
                    self.flip_t += (fastrand::i32(0..4) - fastrand::i32(0..4)) as f32;
                    if before != self.flip_t {
                        break;
                    }
                }
            }
        } else {
            self.t_rot += 0.02;
            self.open -= 0.1;
        }
        self.rot = wrap_pi(self.rot);
        self.t_rot = wrap_pi(self.t_rot);
        let turn = wrap_pi(self.t_rot - self.rot);
        self.rot += turn * 0.4;
        self.open = self.open.clamp(0.0, 1.0);
        self.time += 1;
        self.o_flip = self.flip;
        let target = ((self.flip_t - self.flip) * 0.4).clamp(-0.2, 0.2);
        self.flip_a += (target - self.flip_a) * 0.9;
        self.flip += self.flip_a;
    }

    /// `EnchantTableRenderer.extractRenderState`: the lerped flip, openness
    /// and turn, and the time.
    pub fn render(&self, partial_tick: f32) -> BookRender {
        let lerp = |a: f32, b: f32| a + (b - a) * partial_tick;
        let turn = wrap_pi(self.rot - self.o_rot);
        BookRender {
            flip: lerp(self.o_flip, self.flip),
            open: lerp(self.o_open, self.open),
            time: self.time as f32 + partial_tick,
            y_rot: self.o_rot + turn * partial_tick,
        }
    }
}

/// An enchanting table's book at a frame.
#[derive(Clone, Copy, Debug)]
pub struct BookRender {
    pub flip: f32,
    pub open: f32,
    pub time: f32,
    pub y_rot: f32,
}

/// `ConduitBlockEntity`, as the client runs it.
#[derive(Clone, Debug, Default)]
pub struct ConduitClient {
    pub tick_count: i32,
    pub active: bool,
    pub hunting: bool,
    active_rotation: f32,
    /// `effectBlocks`: the frame blocks standing around it, as of the last
    /// time it looked.
    effect_blocks: Vec<BlockPos>,
    /// `destroyTarget`'s id, from the block entity's `Target`.
    target: Option<uuid::Uuid>,
}

/// A conduit's destroy target as `animateParticles` reads it: where its
/// eyes are and how big it is.
#[derive(Clone, Copy, Debug)]
pub struct ConduitTarget {
    pub eye: DVec3,
    pub width: f32,
    pub height: f32,
}

/// `EntityReference.read`'s UUID, an int array of four.
fn uuid_from_ints(ints: &[i32]) -> Option<uuid::Uuid> {
    let [a, b, c, d] = *ints else {
        return None;
    };
    let word = |i: i32| u128::from(i as u32);
    Some(uuid::Uuid::from_u128(
        word(a) << 96 | word(b) << 64 | word(c) << 32 | word(d),
    ))
}

impl ConduitClient {
    /// `getActiveRotation`, radians.
    pub fn active_rotation(&self, partial_tick: f32) -> f32 {
        (self.active_rotation + partial_tick) * -0.0375
    }

    /// `clientTick` apart from the shape, which `shape` carries on the
    /// ticks that look it up: the frame blocks found, `None` between.
    fn tick(&mut self, shape: Option<Vec<BlockPos>>) {
        self.tick_count += 1;
        if let Some(blocks) = shape {
            self.active = blocks.len() >= 16;
            self.hunting = blocks.len() >= 42;
            self.effect_blocks = blocks;
        }
        if self.active {
            self.active_rotation += 1.0;
        }
    }

    /// The target `animateParticles` needs a look at, if it has one.
    fn target(&self) -> Option<uuid::Uuid> {
        self.target
    }

    /// `ConduitBlockEntity.animationTick`: the `NAUTILUS` particles this
    /// tick spawns, each a position and the velocity argument
    /// `Level.addParticle` takes. `unit` gives numbers in `[0, 1)` and
    /// `one_in_fifty` is true one time in fifty.
    fn animate_particles(
        &self,
        pos: BlockPos,
        target: Option<ConduitTarget>,
        mut unit: impl FnMut() -> f32,
        mut one_in_fifty: impl FnMut() -> bool,
    ) -> Vec<(DVec3, DVec3)> {
        let mut spawns = Vec::new();
        // The cage's bob, `(sin((tick + 35) * 0.1) / 2 + 0.5)` squared plus
        // itself, by 0.3.
        let bob = f64::from(mth_sin((self.tick_count + 35) as f32 * 0.1) / 2.0 + 0.5);
        let bob = (bob * bob + bob) * f64::from(0.3f32);
        let from = DVec3::new(
            f64::from(pos.x) + 0.5,
            f64::from(pos.y) + 1.5 + bob,
            f64::from(pos.z) + 0.5,
        );
        for block in &self.effect_blocks {
            if !one_in_fifty() {
                continue;
            }
            let (dx, dy, dz) = (block.x - pos.x, block.y - pos.y, block.z - pos.z);
            let velocity = DVec3::new(
                f64::from(-0.5 + unit() + dx as f32),
                f64::from(-2.0 + unit() + dy as f32),
                f64::from(-0.5 + unit() + dz as f32),
            );
            spawns.push((from, velocity));
        }
        if let Some(target) = target {
            let velocity = DVec3::new(
                f64::from((-0.5 + unit()) * (3.0 + target.width)),
                f64::from(-1.0 + unit() * target.height),
                f64::from((-0.5 + unit()) * (3.0 + target.width)),
            );
            spawns.push((target.eye, velocity));
        }
        spawns
    }
}

/// Vanilla `BeaconBeamOwner.Section`: an ARGB colour and the blocks it
/// spans, from the beacon up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeamSection {
    pub color: u32,
    pub height: i32,
}

/// `BeaconBlockEntity`'s beam as the client works it out in `tick`.
#[derive(Clone, Debug, Default)]
pub struct BeaconClient {
    /// `beamSections`.
    sections: Vec<BeamSection>,
    /// `levels`: the pyramid's layers.
    levels: u8,
    /// Eternal: the pyramid was counted once, at the first tick with a beam,
    /// instead of waiting for the next multiple of 80 game ticks.
    counted: bool,
}

impl BeaconClient {
    /// `getBeamSections`: none without a pyramid.
    pub fn beam(&self) -> &[BeamSection] {
        if self.levels == 0 {
            &[]
        } else {
            &self.sections
        }
    }

    /// Whether `tick` counts the pyramid (`updateBase`) along with
    /// `sections`: every 80 game ticks while there is a beam.
    fn counts(&self, sections: &[BeamSection], game_time: i64) -> bool {
        (game_time % 80 == 0 || !self.counted) && !sections.is_empty()
    }

    /// `tick`: the column above the beacon scanned for the beam (Eternal:
    /// whole, every tick, rather than ten blocks a tick), and the pyramid's
    /// layers when [`Self::counts`] said so.
    fn tick(&mut self, sections: Vec<BeamSection>, levels: Option<u8>) {
        self.sections = sections;
        if let Some(levels) = levels {
            self.levels = levels;
            self.counted = true;
        }
    }
}

/// What the beam scan needs of a block above the beacon.
pub struct BeamBlock {
    /// `BeaconBeamBlock.getColor().getTextureDiffuseColor()`: the beacon
    /// and stained glass and panes.
    pub tint: Option<u32>,
    /// `getLightDampening`.
    pub dampening: u8,
    pub bedrock: bool,
}

/// `BeaconBlockEntity.tick`'s scan from the beacon at `from` up to `to`: a
/// new section for the first glass, then one for each change of colour,
/// mixed with the one below (`ARGB.average`); nothing at all once a block
/// that stops light (bedrock aside) is reached.
pub fn beam_sections(from: i32, to: i32, block: impl Fn(i32) -> BeamBlock) -> Vec<BeamSection> {
    let mut sections: Vec<BeamSection> = Vec::new();
    for y in from..=to {
        let block = block(y);
        match block.tint {
            Some(color) if sections.len() <= 1 => sections.push(BeamSection { color, height: 1 }),
            Some(color) => {
                let last = sections.last_mut().expect("two sections");
                if last.color == color {
                    last.height += 1;
                } else {
                    let color = average(last.color, color);
                    sections.push(BeamSection { color, height: 1 });
                }
            }
            None => {
                let Some(last) = sections.last_mut() else {
                    return Vec::new();
                };
                if block.dampening >= 15 && !block.bedrock {
                    return Vec::new();
                }
                last.height += 1;
            }
        }
    }
    sections
}

/// `ARGB.average`: each channel's mean, rounded down.
fn average(a: u32, b: u32) -> u32 {
    (0..4).fold(0, |out, i| {
        let shift = i * 8;
        let mean = (((a >> shift) & 0xFF) + ((b >> shift) & 0xFF)) / 2;
        out | (mean << shift)
    })
}

/// `BeaconBlockEntity.updateBase`: how many full layers of base blocks lie
/// under the beacon at `pos`, up to four.
pub fn beacon_levels(pos: BlockPos, min_y: i32, is_base: impl Fn(i32, i32, i32) -> bool) -> u8 {
    let mut levels = 0;
    for i in 1..=4 {
        let y = pos.y - i;
        if y < min_y {
            break;
        }
        for x in pos.x - i..=pos.x + i {
            for z in pos.z - i..=pos.z + i {
                if !is_base(x, y, z) {
                    return levels;
                }
            }
        }
        levels = i as u8;
    }
    levels
}

/// What a block entity carries for drawing, by kind.
#[derive(Clone, Debug, Default)]
pub enum ClientState {
    #[default]
    None,
    Skull(SkullClient),
    Bell(BellClient),
    Book(BookClient),
    Conduit(ConduitClient),
    Beacon(BeaconClient),
    /// A campfire's four slots.
    Campfire(Box<[Option<ItemStackData>; 4]>),
    /// Eternal: a lectern's book, when the server sent it or the lectern's
    /// screen showed it (`ui::book_tooltip`).
    Lectern(Option<Box<ItemStackData>>),
    /// Eternal: a chiseled bookshelf's six slots (`ui::book_tooltip`).
    Shelf(Box<[Option<ItemStackData>; 6]>),
}

impl ClientState {
    pub fn new(kind: BlockEntityKind, nbt: &NbtCompound, registries: &RegistryHolder) -> Self {
        match kind {
            BlockEntityKind::Skull => Self::Skull(SkullClient {
                profile: nbt
                    .get("profile")
                    .and_then(|tag| Profile::from_nbt(tag, &SessionNames(registries)))
                    .map(|profile| HeadProfile::of_profile(&profile)),
                ..SkullClient::default()
            }),
            BlockEntityKind::Bell => Self::Bell(BellClient::default()),
            BlockEntityKind::Beacon => Self::Beacon(BeaconClient::default()),
            BlockEntityKind::EnchantingTable => Self::Book(BookClient::default()),
            BlockEntityKind::Conduit => Self::Conduit(ConduitClient {
                target: nbt
                    .get("Target")
                    .and_then(|tag| tag.int_array())
                    .and_then(uuid_from_ints),
                ..ConduitClient::default()
            }),
            BlockEntityKind::Campfire => Self::Campfire(Box::new(slot_items(nbt, registries))),
            // Eternal: `LecternBlockEntity`'s `Book`.
            BlockEntityKind::Lectern => Self::Lectern(
                nbt.compound("Book")
                    .and_then(|book| {
                        pomme_item::ItemStack::from_nbt(book, &SessionNames(registries))
                    })
                    .and_then(|stack| stack.as_present().cloned())
                    .map(Box::new),
            ),
            BlockEntityKind::ChiseledBookshelf => {
                Self::Shelf(Box::new(slot_items(nbt, registries)))
            }
            _ => Self::None,
        }
    }

    /// An update to the entity already at the position keeps the animation
    /// the client has run, which the data doesn't carry.
    pub fn keep_from(&mut self, old: &Self) {
        match (self, old) {
            (Self::Skull(new), Self::Skull(old)) => {
                new.ticks = old.ticks;
                new.animating = old.animating;
            }
            (Self::Bell(new), Self::Bell(old)) => *new = *old,
            (Self::Book(new), Self::Book(old)) => *new = *old,
            // The target is what the update carries.
            (Self::Conduit(new), Self::Conduit(old)) => {
                new.tick_count = old.tick_count;
                new.active = old.active;
                new.hunting = old.hunting;
                new.active_rotation = old.active_rotation;
                new.effect_blocks = old.effect_blocks.clone();
            }
            // Eternal: a lectern's update without the book keeps the one
            // its screen showed.
            (Self::Lectern(new @ None), Self::Lectern(old)) => *new = old.clone(),
            _ => {}
        }
    }
}

/// `CampfireBlockEntity.loadAdditional`'s and
/// `ChiseledBookShelfBlockEntity`'s: the `Items` list into `N` slots.
fn slot_items<const N: usize>(
    nbt: &NbtCompound,
    registries: &RegistryHolder,
) -> [Option<ItemStackData>; N] {
    let mut items: [Option<ItemStackData>; N] = std::array::from_fn(|_| None);
    let Some(list) = nbt.list("Items").and_then(|list| list.compounds()) else {
        return items;
    };
    for item in list {
        let slot = item.byte("Slot").unwrap_or(0);
        let Some(slot) = items.get_mut(usize::from(slot as u8)) else {
            continue;
        };
        *slot = pomme_item::ItemStack::from_nbt(item, &SessionNames(registries))
            .and_then(|stack| stack.as_present().cloned());
    }
    items
}

/// `ConduitBlockEntity.updateShape`: the frame blocks that stand around
/// `pos`, or none when it isn't in a 3x3x3 of water.
fn conduit_frame_blocks(
    chunks: &ChunkStore,
    blocks: &BlockRegistry,
    pos: BlockPos,
) -> Vec<BlockPos> {
    use eternal_world::block::FluidKind;
    let state_at = |dx: i32, dy: i32, dz: i32| {
        let state = chunks.get_block_state(pos.x + dx, pos.y + dy, pos.z + dz);
        blocks.block_state_data(state)
    };
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if state_at(dx, dy, dz).fluid().kind != FluidKind::Water {
                    return Vec::new();
                }
            }
        }
    }
    let mut found = Vec::new();
    for dx in -2i32..=2 {
        for dy in -2i32..=2 {
            for dz in -2i32..=2 {
                let (ax, ay, az) = (dx.abs(), dy.abs(), dz.abs());
                if ax <= 1 && ay <= 1 && az <= 1 {
                    continue;
                }
                let on_frame = (dx == 0 && (ay == 2 || az == 2))
                    || (dy == 0 && (ax == 2 || az == 2))
                    || (dz == 0 && (ax == 2 || ay == 2));
                if on_frame
                    && matches!(
                        state_at(dx, dy, dz).id(),
                        "prismarine" | "prismarine_bricks" | "sea_lantern" | "dark_prismarine"
                    )
                {
                    found.push(BlockPos::new(pos.x + dx, pos.y + dy, pos.z + dz));
                }
            }
        }
    }
    found
}

/// `CampfireBlockEntity.particleTick`, which runs only for a lit campfire:
/// its smoke and its cooking smoke, as `(kind, position, velocity)`.
pub fn campfire_particles(
    chunks: &ChunkStore,
    blocks: &BlockRegistry,
) -> Vec<(crate::particle::ServerParticleKind, DVec3, DVec3)> {
    use eternal_world::block::direction::Direction;
    let mut out = Vec::new();
    for (pos, entity) in chunks.block_entities.client_states() {
        let ClientState::Campfire(slots) = &entity.client else {
            continue;
        };
        let data = blocks.block_state_data(chunks.get_block_state(pos.x, pos.y, pos.z));
        let props = data.properties();
        if props.get("lit") != Some("true") {
            continue;
        }
        let facing = match props.get("facing") {
            Some("north") => Direction::North,
            Some("west") => Direction::West,
            Some("east") => Direction::East,
            _ => Direction::South,
        };
        let signal = props.get("signal_fire") == Some("true");
        let cooking = std::array::from_fn(|i| slots[i].is_some());
        out.extend(crate::particle::campfire_particles(
            *pos, signal, facing, cooking,
        ));
    }
    out
}

/// One game tick of every block entity's client state, as vanilla's client
/// runs them: bells, enchanting tables' books, skulls (which read their
/// block's `powered`) and conduits (which look their frame up every 40
/// ticks). `players` are the positions of those not in spectator mode.
/// `target` finds the entity a conduit's `Target` names. Returns the
/// `NAUTILUS` particles the conduits spawn, each a position and velocity.
pub fn tick(
    chunks: &mut ChunkStore,
    blocks: &BlockRegistry,
    players: &[DVec3],
    game_time: i64,
    target: &dyn Fn(uuid::Uuid) -> Option<ConduitTarget>,
) -> Vec<(DVec3, DVec3)> {
    let mut spawns = Vec::new();
    let mut skulls: Vec<BlockPos> = Vec::new();
    let mut conduits: Vec<BlockPos> = Vec::new();
    let mut beacons: Vec<BlockPos> = Vec::new();
    for (pos, entity) in chunks.block_entities.client_states_mut() {
        match &mut entity.client {
            ClientState::Bell(bell) => bell.tick(),
            ClientState::Book(book) => book.tick(nearest_within_three(players, pos)),
            ClientState::Skull(_) => skulls.push(*pos),
            ClientState::Conduit(_) => conduits.push(*pos),
            ClientState::Beacon(_) => beacons.push(*pos),
            _ => {}
        }
    }
    for pos in skulls {
        let state = chunks.get_block_state(pos.x, pos.y, pos.z);
        let powered = blocks.block_state_data(state).properties().get("powered") == Some("true");
        if let Some(ClientState::Skull(skull)) = chunks
            .block_entities
            .client_state_mut(&pos)
            .map(|entity| &mut entity.client)
        {
            skull.tick(powered);
        }
    }
    for pos in conduits {
        let shape = (game_time % 40 == 0).then(|| conduit_frame_blocks(chunks, blocks, pos));
        if let Some(ClientState::Conduit(conduit)) = chunks
            .block_entities
            .client_state_mut(&pos)
            .map(|entity| &mut entity.client)
        {
            conduit.tick(shape);
            let target = conduit.target().and_then(target);
            spawns.extend(
                conduit.animate_particles(pos, target, fastrand::f32, || fastrand::u32(0..50) == 0),
            );
        }
    }
    let top = chunks.min_y() + chunks.height() as i32 - 1;
    for pos in beacons {
        let data = |x, y, z| blocks.block_state_data(chunks.get_block_state(x, y, z));
        let sections = beam_sections(pos.y, top, |y| beam_block(data(pos.x, y, pos.z)));
        let counts = chunks
            .block_entities
            .get(&pos)
            .is_some_and(|entity| match &entity.client {
                ClientState::Beacon(beacon) => beacon.counts(&sections, game_time),
                _ => false,
            });
        let levels = counts.then(|| {
            beacon_levels(pos, chunks.min_y(), |x, y, z| {
                // `BlockTags.BEACON_BASE_BLOCKS`.
                matches!(
                    data(x, y, z).id(),
                    "iron_block"
                        | "gold_block"
                        | "emerald_block"
                        | "diamond_block"
                        | "netherite_block"
                )
            })
        });
        if let Some(ClientState::Beacon(beacon)) = chunks
            .block_entities
            .client_state_mut(&pos)
            .map(|entity| &mut entity.client)
        {
            beacon.tick(sections, levels);
        }
    }
    spawns
}

/// What the beam scan reads of a block: the beacon is white, stained glass
/// and panes their dye's `getTextureDiffuseColor`.
fn beam_block(data: &BlockStateData) -> BeamBlock {
    let id = data.id();
    let tint = if id == "beacon" {
        Some(0)
    } else {
        id.strip_suffix("_stained_glass")
            .or_else(|| id.strip_suffix("_stained_glass_pane"))
            .and_then(|dye| {
                eternal_world::block::entity_kinds::DYE_COLOR_NAMES
                    .iter()
                    .position(|name| *name == dye)
            })
    }
    .map(|dye| {
        let [r, g, b, _] = eternal_world::block::entity_kinds::dye_color_tint(dye as u8);
        let channel = |c: f32| (c * 255.0).round() as u32;
        0xFF00_0000 | channel(r) << 16 | channel(g) << 8 | channel(b)
    });
    BeamBlock {
        tint,
        dampening: data.light_props().dampening,
        bedrock: id == "bedrock",
    }
}

/// `Level.getNearestPlayer(x, y, z, 3.0, false)` for the block at `pos`: the
/// closest player within three blocks of its centre, as an offset from it.
fn nearest_within_three(players: &[DVec3], pos: &BlockPos) -> Option<(f64, f64)> {
    let centre = DVec3::new(
        f64::from(pos.x) + 0.5,
        f64::from(pos.y) + 0.5,
        f64::from(pos.z) + 0.5,
    );
    players
        .iter()
        .map(|player| (player.distance_squared(centre), *player))
        .filter(|&(distance, _)| distance < 9.0)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, player)| (player.x - centre.x, player.z - centre.z))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skulls_and_wall_heads_are_told_apart() {
        use crate::renderer::block_entity_model::SkullKind;
        assert_eq!(
            skull_kind("wither_skeleton_skull"),
            Some((SkullKind::WitherSkeleton, false))
        );
        assert_eq!(
            skull_kind("wither_skeleton_wall_skull"),
            Some((SkullKind::WitherSkeleton, true))
        );
        assert_eq!(
            skull_kind("player_wall_head"),
            Some((SkullKind::Player, true))
        );
        assert_eq!(skull_kind("dragon_head"), Some((SkullKind::Dragon, false)));
        assert_eq!(skull_kind("stone"), None);
    }

    #[test]
    fn a_bell_shakes_for_fifty_ticks_after_a_ring() {
        let mut bell = BellClient::default();
        assert!(bell.render(0.0).is_none());
        bell.trigger_event(1, 2);
        assert_eq!(bell.render(0.5), Some((0.5, 2)));
        for _ in 0..49 {
            bell.tick();
        }
        assert!(bell.render(0.0).is_some());
        bell.tick();
        assert!(bell.render(0.0).is_none(), "the shake ended");
        bell.trigger_event(0, 2);
        assert!(bell.render(0.0).is_none(), "only event 1 rings it");
    }

    #[test]
    fn a_skull_animates_only_while_powered() {
        let mut skull = SkullClient::default();
        assert!(!skull.moves());
        skull.tick(true);
        skull.tick(true);
        assert_eq!(skull.animation(0.5), 2.5);
        skull.tick(false);
        assert_eq!(skull.animation(0.5), 2.0, "holds where it stopped");
        assert!(skull.moves());
    }

    #[test]
    fn a_book_opens_when_a_player_is_near_and_shuts_when_not() {
        let mut book = BookClient::default();
        for _ in 0..12 {
            book.tick(Some((1.0, 0.0)));
        }
        assert_eq!(book.open, 1.0);
        assert!(book.rot.abs() < 0.2, "turns toward the player on +x");
        for _ in 0..12 {
            book.tick(None);
        }
        assert_eq!(book.open, 0.0);
        assert_eq!(book.time, 24);
    }

    #[test]
    fn the_nearest_player_within_three_blocks_is_found() {
        let pos = BlockPos::new(0, 0, 0);
        let far = DVec3::new(10.0, 0.5, 0.5);
        let near = DVec3::new(2.5, 0.5, 0.5);
        let nearer = DVec3::new(0.5, 0.5, 1.5);
        assert_eq!(nearest_within_three(&[far], &pos), None);
        assert_eq!(
            nearest_within_three(&[near, nearer, far], &pos),
            Some((0.0, 1.0))
        );
    }

    #[test]
    fn a_conduit_runs_its_shape_every_forty_ticks() {
        let mut conduit = ConduitClient::default();
        let blocks = |count: i32| (0..count).map(|x| BlockPos::new(x, 0, 2)).collect();
        conduit.tick(Some(blocks(20)));
        assert!(conduit.active && !conduit.hunting);
        conduit.tick(None);
        assert!(conduit.active, "no new look between");
        conduit.tick(Some(blocks(45)));
        assert!(conduit.hunting);
        conduit.tick(Some(blocks(3)));
        assert!(!conduit.active && !conduit.hunting);
    }

    #[test]
    fn a_conduit_sends_nautilus_from_each_frame_block_and_its_target() {
        let mut conduit = ConduitClient::default();
        conduit.tick(Some(vec![BlockPos::new(12, 5, 7), BlockPos::new(10, 3, 9)]));
        let pos = BlockPos::new(10, 5, 7);
        // Every block's one-in-fifty comes up, every roll is half.
        let spawns = conduit.animate_particles(pos, None, || 0.5, || true);
        assert_eq!(spawns.len(), 2);
        let (from, velocity) = spawns[0];
        assert_eq!((from.x, from.z), (10.5, 7.5));
        assert!(
            from.y > 6.5 && from.y < 7.3,
            "the cage's height: {}",
            from.y
        );
        // `-0.5 + r + (block - conduit)`: toward the conduit from its frame.
        assert_eq!(velocity, DVec3::new(2.0, -1.5, 0.0));
        // None come up when no roll does.
        assert!(
            conduit
                .animate_particles(pos, None, || 0.5, || false)
                .is_empty()
        );
        let target = ConduitTarget {
            eye: DVec3::new(1.0, 2.0, 3.0),
            width: 1.0,
            height: 2.0,
        };
        let spawns = conduit.animate_particles(pos, Some(target), || 0.5, || false);
        assert_eq!(spawns, vec![(target.eye, DVec3::new(0.0, 0.0, 0.0))]);
    }

    #[test]
    fn a_conduits_target_reads_as_an_int_array_uuid() {
        let id = uuid::Uuid::from_u128(0x0123_4567_89ab_cdef_fedc_ba98_7654_3210);
        assert_eq!(
            uuid_from_ints(&[
                0x0123_4567,
                0x89ab_cdefu32 as i32,
                0xfedc_ba98u32 as i32,
                0x7654_3210
            ]),
            Some(id)
        );
        assert_eq!(uuid_from_ints(&[1, 2]), None);
    }
}

#[cfg(test)]
mod beacon_tests {
    use super::*;

    const WHITE: u32 = 0xFFF9_FFFE;
    const RED: u32 = 0xFFB0_2E26;
    const BLUE: u32 = 0xFF3C_44AA;

    fn column(blocks: &[(Option<u32>, u8)]) -> Vec<BeamSection> {
        beam_sections(0, blocks.len() as i32 - 1, |y| {
            let (tint, dampening) = blocks[y as usize];
            BeamBlock {
                tint,
                dampening,
                bedrock: false,
            }
        })
    }

    /// The beacon's own white, then the first glass's colour unmixed, then
    /// each change mixed with the one below; air lengthens the last.
    #[test]
    fn glass_colours_the_beam_as_vanilla_mixes_it() {
        let air = (None, 0);
        let sections = column(&[(Some(WHITE), 1), (Some(RED), 0), air, (Some(BLUE), 0), air]);
        assert_eq!(
            sections,
            [
                BeamSection {
                    color: WHITE,
                    height: 1
                },
                BeamSection {
                    color: RED,
                    height: 2
                },
                BeamSection {
                    color: average(RED, BLUE),
                    height: 2
                },
            ]
        );
        assert_eq!(average(RED, BLUE), 0xFF76_3968);
    }

    /// A block that stops light ends the beam outright.
    #[test]
    fn an_opaque_block_stops_it() {
        assert!(column(&[(Some(WHITE), 1), (None, 0), (None, 15)]).is_empty());
    }

    /// Full layers of base blocks count, up to four; a gap ends the count.
    #[test]
    fn the_pyramid_counts_full_layers() {
        let pos = BlockPos::new(0, 10, 0);
        assert_eq!(beacon_levels(pos, -64, |_, y, _| y >= 6), 4);
        assert_eq!(beacon_levels(pos, -64, |_, y, _| y >= 8), 2);
        assert_eq!(beacon_levels(pos, -64, |x, y, _| y >= 6 && x != 2), 1);
        assert_eq!(beacon_levels(pos, -64, |_, _, _| false), 0);
    }
}
