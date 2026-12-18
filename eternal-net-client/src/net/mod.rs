pub mod address;
mod advancement_wire;
// Eternal: statistics, for the Statistics screen.
mod block_wire;
mod border_wire;
// Eternal: filled maps.
pub mod bundle;
pub mod capture;
pub mod chat;
pub mod chat_security;
pub use eternal_game::net::chat_verify; // Eternal: in eternal-game (2026-12-15)
pub mod chunk_batch;
pub mod chunk_wire;
pub use eternal_game::net::server_event; // Eternal: in eternal-game (2026-12-15)
pub use eternal_net::commands; // Eternal: own crate (2026-12-15)
mod commands_wire;
mod config_wire;
pub mod conn;
pub mod connection;
mod container_wire;
pub mod cookies;
pub mod crypt; // Eternal: the cpu-bench reads it
mod dialog;
mod entity_data;
pub mod entity_wire;
mod environment_wire;
pub mod frame;
pub mod handler;
pub use eternal_http as http; // Eternal: its own crate (2026-12-15)
mod hud_wire;
pub use eternal_game::net::item_codec; // Eternal: in eternal-game (2026-12-15)
pub mod known_packs;
mod legacy_biome_colors; // Eternal: sky colours for pre-26 servers
pub mod level_shape; // Eternal: chunk parse state shared with the game thread
mod lifecycle_wire;
mod map_wire;
pub mod misc_wire;
mod player_info_wire;
mod player_wire;
pub mod protocol_hint; // Eternal: per-server protocol preferences
mod recipe_wire;
pub use eternal_game::net::registry_holder; // Eternal: in eternal-game (2026-12-15)
pub mod resolve;
mod resource_pack_wire;
mod scoreboard_wire;
pub use eternal_game::net::sender; // Eternal: in eternal-game (2026-12-15)
pub mod server_separator;
pub mod session;
mod session_keys;
mod sound_wire;
pub mod stats_wire;
pub mod stream;
pub use eternal_net::translate; // Eternal: own crate (2026-12-15)
// Eternal: click hashes against vanilla's.
#[cfg(test)]
mod item_hash_vanilla_data;
#[cfg(test)]
mod item_hash_vanilla_tests;
mod voice_wire; // Eternal
mod waypoint_wire;
#[cfg(test)]
mod wire_corpus;
#[cfg(test)]
mod wire_tests;

use std::sync::Arc;

use eternal_core::components::Position;
use eternal_game::entity::MetaValue;
use eternal_game::entity::villager::{VillagerKind, VillagerProfession};
use eternal_world::position::{BlockPos, ChunkPos};
use glam::DVec3;
use pomme_block::BlockState;
use pomme_item::ItemStack;
use pomme_item::components::EquipmentSlot;
use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::serverbound::InteractionHand;
use pomme_registry::builtin::{BlockEntityKind, EntityKind};
use simdnbt::owned::NbtCompound;

/// A packet's per-column light payload (chunk load or standalone update):
/// present sections listed in `*_updates`, selected by `*_y_mask`, with
/// `empty_*_y_mask` marking explicitly-zero sections.
pub struct PacketLightData {
    pub sky_updates: Arc<Box<[Box<[u8]>]>>,
    pub block_updates: Arc<Box<[Box<[u8]>]>>,
    pub sky_y_mask: eternal_world::light::BitSet,
    pub block_y_mask: eternal_world::light::BitSet,
    pub empty_sky_y_mask: eternal_world::light::BitSet,
    pub empty_block_y_mask: eternal_world::light::BitSet,
}

/// A pomme-protocol `read`: decodes packet `name`, or `None` if it isn't one
/// the reader owns.
type RawRead<P> = fn(&str, &mut Reader) -> Option<DecodeResult<P>>;

/// Decodes a native game packet with `read`; a frame with bytes left over is
/// malformed.
fn read_raw_packet<P>(packet_id: u32, payload: &[u8], read: RawRead<P>) -> Option<DecodeResult<P>> {
    use pomme_protocol::{Direction, PacketTable, Phase};

    let name = PacketTable::native().name_of(Phase::Game, Direction::Clientbound, packet_id)?;
    let mut r = Reader::new(payload);
    Some(read(name, &mut r)?.and_then(|packet| {
        r.ensure_eof()?;
        Ok(packet)
    }))
}

/// [`read_raw_packet`] on a whole native game frame, its id first.
fn read_raw_frame<P>(raw: &[u8], read: RawRead<P>) -> Option<DecodeResult<P>> {
    let mut r = Reader::new(raw);
    let id = r.varint().ok()?;
    read_raw_packet(id, &raw[r.pos()..], read)
}

/// A `GameType` id as the client stores it; `GameType.byId` maps an unknown id
/// to SURVIVAL.
fn game_type(id: u32) -> u8 {
    if id <= 3 { id as u8 } else { 0 }
}

/// An optional field converted with `convert`, which failing drops the
/// packet.
fn present<T, U>(value: Option<T>, convert: impl FnOnce(T) -> Option<U>) -> Option<Option<U>> {
    match value {
        Some(value) => convert(value).map(Some),
        None => Some(None),
    }
}

/// `ClientboundGameEventPacket`'s weather changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Weather {
    StartRaining,
    StopRaining,
    RainLevel(f32),
    ThunderLevel(f32),
}

/// A dimension type's fields the client uses, from login and respawn.
pub struct DimensionInfo {
    pub height: u32,
    pub min_y: i32,
    pub has_skylight: bool,
    pub cardinal_light: eternal_game::world::block::model::CardinalLightType,
    /// Dimension-type `ambient_light`, the lightmap's floor.
    pub ambient_light: f32,
    /// The `world_clock` driving this dimension's day time.
    pub default_clock: Option<String>,
    /// The level is superflat (`ClientLevelData.isFlat`), which drops its
    /// horizon and void darkness to the world's floor.
    pub flat: bool,
    /// The lightmap's and the sky's attribute layers.
    pub environment: Box<eternal_game::world::environment::Environment>,
}

/// The painting variants' registry, which also names its tags.
pub const PAINTING_VARIANT_REGISTRY: &str = "minecraft:painting_variant";
pub const ENCHANTMENT_REGISTRY: &str = "minecraft:enchantment";

pub enum NetworkEvent {
    /// Ordered before login/configuration events on both transports.
    ProtocolSelected {
        protocol: i32,
    },
    /// Login is done: configuration starts, or play where there is none.
    LoggedIn,
    Connected,
    Registries(Arc<eternal_game::net::registry_holder::RegistryHolder>),
    /// The `minecraft:dialog` registry with its tags, sent with `Registries`
    /// and again whenever a tag update replaces the dialog tags.
    DialogRegistry(Arc<eternal_game::dialog::DialogRegistry>),
    ItemTags(eternal_game::recipe::ItemTags),
    /// The painting variants `#minecraft:placeable` lists, by registry id.
    PlaceablePaintings(Vec<i32>),
    /// Eternal: the `minecraft:damage_type` ids of `#minecraft:no_hurt_sound`.
    NoHurtSoundDamage(Vec<i32>),
    BlockTags {
        tags: Vec<(String, Vec<i32>)>,
    },
    BiomeColors {
        colors:
            std::collections::HashMap<u32, eternal_render::renderer::chunk::mesher::BiomeClimate>,
    },
    /// `LEVEL_CHUNKS_LOAD_START`: the server has started sending the level.
    LevelChunksLoadStart,
    /// `WIN_GAME`: the player left the End through its exit portal, and the
    /// server waits for `PERFORM_RESPAWN` to bring it back.
    WinGame,
    DimensionInfo(DimensionInfo),
    ChunkLoaded {
        pos: ChunkPos,
        /// Eternal: parsed on the network thread, in packet order.
        chunk: Box<eternal_world::chunk::Chunk>,
        light: PacketLightData,
    },
    /// Standalone server light correction (`ClientboundLightUpdate`).
    LightUpdate {
        pos: ChunkPos,
        light: PacketLightData,
    },
    ChunkUnloaded {
        pos: ChunkPos,
    },
    /// Each column's new biome containers, one per section.
    ChunkBiomes {
        chunks: Vec<(ChunkPos, Box<[u8]>)>,
    },
    ChunkCacheCenter {
        x: i32,
        z: i32,
    },
    Ping {
        id: u32,
    },
    PlayerPosition {
        /// Teleport id to acknowledge.
        id: u32,
        change: pomme_protocol::entity::PositionMoveRotation,
        relative: pomme_protocol::entity::Relative,
    },
    PlayerRotation {
        y_rot: f32,
        relative_y: bool,
        x_rot: f32,
        relative_x: bool,
    },
    PlayerHealth {
        health: f32,
        food: u32,
        saturation: f32,
    },
    PlayerExperience {
        progress: f32,
        level: i32,
    },
    UpdateMobEffect {
        entity_id: i32,
        effect: eternal_core::mob_effect::MobEffectInstance,
    },
    RemoveMobEffect {
        entity_id: i32,
        effect_id: u32,
    },
    ClearMobEffects,
    SetPassengers {
        vehicle: i32,
        passengers: Vec<i32>,
    },
    EntityEquipment {
        entity_id: i32,
        slots: Vec<(EquipmentSlot, ItemStack)>,
    },
    /// Eternal: `bundle_delimiter`; the packets between two apply together.
    BundleDelimiter,
    /// Eternal: a packet pomme used to skip; see `misc_wire`.
    Server(misc_wire::ServerEvent),
    Waypoint {
        operation: pomme_protocol::waypoint::WaypointOperation,
        waypoint: pomme_protocol::waypoint::TrackedWaypoint,
    },
    EntityAttributesUpdate {
        entity_id: i32,
        snapshots: Vec<eternal_core::attribute::AttributeSnapshot>,
    },
    ContainerContent {
        container_id: i32,
        items: Vec<ItemStack>,
        carried: ItemStack,
        state_id: u32,
    },
    ContainerSlot {
        container_id: i32,
        index: u16,
        item: ItemStack,
        state_id: u32,
    },
    /// `SetPlayerInventory`, indexed by vanilla `Inventory` slot.
    PlayerInventorySlot {
        index: u32,
        item: ItemStack,
    },
    HeldSlot {
        slot: u8,
    },
    /// A menu data value (furnace lit/cook progress, etc.).
    ContainerData {
        container_id: i32,
        id: u16,
        value: u16,
    },
    /// `ClientboundMerchantOffersPacket`.
    MerchantOffers {
        container_id: i32,
        offers: Vec<eternal_game::trade::Offer>,
        level: i32,
        xp: i32,
        show_progress: bool,
        can_restock: bool,
    },
    OpenScreen {
        container_id: i32,
        menu_type: pomme_registry::builtin::MenuKind,
        title: String,
        /// Eternal: the title's styled runs (fonts, colours, objects).
        title_spans: Vec<eternal_text::text_span::TextSpan>,
    },
    // Eternal: `ClientboundMountScreenOpenPacket`.
    MountScreenOpen {
        container_id: i32,
        columns: u32,
        entity_id: i32,
    },
    /// Eternal: `ClientboundOpenBookPacket`: show the written book held in
    /// `hand`.
    OpenBook {
        hand: u32,
    },
    /// Eternal: `ClientboundCodeOfConductPacket`, in configuration.
    CodeOfConduct {
        text: String,
    },
    OpenSignEditor {
        pos: eternal_world::position::BlockPos,
        is_front_text: bool,
    },
    ContainerClosed,
    /// The server's correction of the vehicle the player steers.
    MoveVehicle {
        position: DVec3,
        y_rot_deg: f32,
        x_rot_deg: f32,
    },
    CursorItem {
        item: ItemStack,
    },
    ChatMessage {
        /// Preserves keybind references for resolution using the app's current
        /// bindings.
        component: Box<eternal_text::chat_component::Component>,
        /// Same bound chat type decorated from the signed body with unsigned
        /// content removed, for Vanilla's `onlyShowSecureChat` path.
        secure_component: Option<Box<eternal_text::chat_component::Component>>,
        missing_profile_component: Option<Box<eternal_text::chat_component::Component>>,
        signature: Option<[u8; 256]>,
        sender_uuid: Option<uuid::Uuid>,
        signed_body: Option<eternal_game::net::chat_verify::SignedChatBody>,
        source: eternal_game::chat::ChatMessageSource,
        tag: Option<eternal_game::chat::ChatMessageTag>,
    },
    DeleteChatMessage {
        signature: [u8; 256],
    },
    ActionBar {
        component: eternal_text::chat_component::Component,
    },
    ServerLinks {
        links: Vec<eternal_game::dialog::ServerLink>,
    },
    ShowDialog {
        dialog: eternal_game::dialog::DialogReference,
    },
    ClearDialog,
    BossBarUpdate {
        id: uuid::Uuid,
        op: eternal_game::boss_bar::BossBarOp,
    },
    AdvancementsUpdate(Box<eternal_game::advancement::AdvancementsUpdate>),
    /// Eternal: `award_stats`, for the Statistics screen.
    Stats(Vec<stats_wire::Stat>),
    RecipeBookAdd {
        entries: Vec<eternal_game::recipe::RecipeBookAddEntry>,
        replace: bool,
    },
    RecipeBookRemove {
        ids: Vec<eternal_game::recipe::RecipeDisplayId>,
    },
    RecipeBookSettings(eternal_game::recipe::RecipeBookSettings),
    RecipeData(eternal_game::recipe::RecipeData),
    GhostRecipe(Box<eternal_game::recipe::GhostRecipe>),
    RecipeToastAdd {
        entries: Vec<eternal_game::advancement::RecipeToastEntry>,
    },
    TitleText {
        spans: Vec<eternal_text::text_span::TextSpan>,
    },
    SubtitleText {
        spans: Vec<eternal_text::text_span::TextSpan>,
    },
    TitlesAnimation {
        fade_in: i32,
        stay: i32,
        fade_out: i32,
    },
    ClearTitles {
        reset_times: bool,
    },
    ScoreboardObjective {
        name: String,
        display: Option<Vec<eternal_text::text_span::TextSpan>>,
        number_format: Option<eternal_game::scoreboard::ScoreNumberFormat>,
    },
    ScoreboardDisplay {
        name: Option<String>,
    },
    ScoreboardScore {
        owner: String,
        objective: String,
        score: i32,
        display: Option<Vec<eternal_text::text_span::TextSpan>>,
        number_format: Option<eternal_game::scoreboard::ScoreNumberFormat>,
    },
    ScoreboardReset {
        owner: String,
        objective: Option<String>,
    },
    ScoreboardTeam {
        name: String,
        display_name: Vec<eternal_text::text_span::TextSpan>,
        prefix: Vec<eternal_text::text_span::TextSpan>,
        suffix: Vec<eternal_text::text_span::TextSpan>,
        color: [f32; 4],
        fill_color: Option<u32>,
        collision_rule: eternal_game::scoreboard::CollisionRule,
        name_tag_visibility: eternal_game::scoreboard::NameTagVisibility,
        options: eternal_game::scoreboard::TeamOptions,
        members: Option<Vec<String>>,
    },
    ScoreboardTeamMembers {
        name: String,
        members: Vec<String>,
        join: bool,
    },
    ScoreboardTeamRemoved {
        name: String,
    },
    CommandTree {
        tree: Arc<eternal_net::commands::CommandTree>,
    },
    CommandSuggestions {
        id: u32,
        /// Offset into the command string (as sent, including the leading `/`)
        /// where the completed range begins.
        start: usize,
        options: Vec<eternal_game::chat::ChatSuggestion>,
    },
    BlockUpdate {
        pos: BlockPos,
        state: BlockState,
    },
    BlockChangedAck {
        seq: u32,
    },
    SectionBlocksUpdate {
        updates: Vec<(BlockPos, BlockState)>,
    },
    BlockEntitySync {
        chunk_pos: ChunkPos,
        entries: Vec<(BlockPos, BlockEntityKind, NbtCompound)>,
    },
    BlockEntityUpdate {
        pos: BlockPos,
        kind: BlockEntityKind,
        nbt: NbtCompound,
    },
    BlockEvent {
        pos: BlockPos,
        action_id: u8,
        action_parameter: u8,
    },
    PlaySound {
        sound: eternal_audio::SoundRef,
        category: u8,
        pos: Position,
        volume: f32,
        pitch: f32,
        seed: u64,
    },
    PlayEntitySound {
        sound: eternal_audio::SoundRef,
        category: u8,
        entity_id: i32,
        volume: f32,
        pitch: f32,
        seed: u64,
    },
    StopSound {
        sound_id: Option<String>,
        category: Option<u8>,
    },
    TimeUpdate {
        game_time: u64,
        /// Every world clock by name.
        clocks: Vec<(String, pomme_protocol::lifecycle::ClockState)>,
    },
    WeatherUpdate(Weather),
    InitializeBorder(eternal_game::world::border::WorldBorderInit),
    /// Eternal: `ClientboundMapItemDataPacket`.
    MapItemData(eternal_game::world::map::MapUpdate),
    SetBorderCenter {
        center_x: f64,
        center_z: f64,
    },
    /// The border's size moves from `old_size` to `new_size` over
    /// `lerp_ticks` game ticks.
    SetBorderLerpSize {
        old_size: f64,
        new_size: f64,
        lerp_ticks: i64,
    },
    SetBorderSize {
        size: f64,
    },
    SetBorderWarningDelay {
        warning_time: i32,
    },
    SetBorderWarningDistance {
        warning_blocks: i32,
    },
    GameModeChanged {
        game_mode: u8,
        /// `Some` = authoritative previous mode from login/respawn (which may
        /// itself be absent); `None` = derive from the mode being replaced
        /// (the GameEvent packet carries no previous mode).
        previous: Option<Option<u8>>,
    },
    /// Eternal: what login and respawn say apart from the dimension's shape,
    /// for telling the worlds behind one address apart.
    WorldIdentity {
        seed: i64,
        dimension_type: String,
        flat: bool,
        sea_level: i32,
    },
    DimensionName {
        name: String,
        /// From a login rather than a respawn.
        login: bool,
    },
    PlayerAbilitiesChanged {
        flying: bool,
        can_fly: bool,
        flying_speed: f32,
        walking_speed: f32,
    },
    ServerViewDistance {
        distance: u32,
    },
    ServerSimulationDistance {
        distance: u32,
    },
    TickingState {
        tick_rate: f32,
        frozen: bool,
    },
    /// `ClientboundUpdateEnabledFeaturesPacket`, as far as the client reads
    /// it.
    EnabledFeatures {
        minecart_improvements: bool,
    },
    MinecartSteps {
        id: i32,
        steps: Vec<pomme_protocol::entity::MinecartStep>,
    },
    TickingStep {
        ticks: i32,
    },
    EntitySpawned {
        id: i32,
        uuid: uuid::Uuid,
        entity_type: EntityKind,
        position: Position,
        velocity: DVec3,
        x_rot_deg: f32,
        y_rot_deg: f32,
        head_y_rot_deg: f32,
        /// `ClientboundAddEntityPacket.data`: a projectile's owner id, a
        /// hanging entity's 3D direction.
        data: i32,
    },
    EntityMoved {
        id: i32,
        dx: f64,
        dy: f64,
        dz: f64,
        on_ground: bool,
    },
    EntityMovedRotated {
        id: i32,
        dx: f64,
        dy: f64,
        dz: f64,
        y_rot_deg: f32,
        x_rot_deg: f32,
        on_ground: bool,
    },
    EntityRotated {
        id: i32,
        y_rot_deg: f32,
        x_rot_deg: f32,
        on_ground: bool,
    },
    EntityMotion {
        id: i32,
        velocity: DVec3,
    },
    PlayerKnockback {
        delta: DVec3,
    },
    /// 26.4's `add_entity_motion`: an impulse added to an entity's velocity.
    EntityImpulse {
        id: i32,
        impulse: DVec3,
    },
    /// Vanilla `ClientboundCooldownPacket`: a zero duration ends it.
    ItemCooldown {
        group: String,
        duration: i32,
    },
    EntityTeleported {
        id: i32,
        position: Position,
        /// `TeleportEntity` applies the packet's velocity; `EntityPositionSync`
        /// doesn't (vanilla `setValuesFromPositionPacket` vs
        /// `handleEntityPositionSync`).
        velocity: Option<DVec3>,
        y_rot_deg: f32,
        x_rot_deg: f32,
        on_ground: bool,
    },
    LevelEvent {
        event_type: u32,
        pos: BlockPos,
        data: u32,
    },
    /// `ClientLevel.trackExplosionEffects`: the block particles of an
    /// explosion, spawned over the next tick.
    TrackExplosion(eternal_game::particle::TrackedExplosion),
    /// `ClientboundLevelParticles`. The handler drops unimplemented particle
    /// kinds and the `always_show` flag (it only matters below
    /// `ParticleStatus::All`, and pomme has no particles setting).
    LevelParticles {
        kind: eternal_game::particle::ServerParticleKind,
        override_limiter: bool,
        pos: DVec3,
        x_dist: f32,
        y_dist: f32,
        z_dist: f32,
        max_speed: f32,
        count: u32,
    },
    EntitiesRemoved {
        ids: Vec<i32>,
    },
    /// An item stack entity-data value; `index` tells an item entity's or
    /// thrown item's (8) from an item frame's (9).
    EntityItemData {
        id: i32,
        index: u8,
        item_name: String,
        item_id: u32,
        damage: i32,
        count: i32,
        stack: pomme_item::ItemStackData,
    },
    /// An empty item stack entity-data value at `index`.
    EntityItemCleared {
        id: i32,
        index: u8,
    },
    /// `Painting.DATA_PAINTING_VARIANT_ID`.
    PaintingVariant {
        id: i32,
        variant: pomme_protocol::entity_data::PaintingVariant,
    },
    /// Entity event 32, `ArmorStand.handleEntityEvent`'s wobble.
    ArmorStandHit {
        id: i32,
    },
    EntityHeadRotation {
        id: i32,
        head_y_rot_deg: f32,
    },
    /// A raw scalar entity-data value; `EntityStore::apply_entity_data`
    /// resolves its meaning per (kind, index) like vanilla's
    /// `onSyncedDataUpdated`.
    EntityData {
        id: i32,
        index: u8,
        value: MetaValue,
    },
    /// `Entity.DATA_POSE`: a `Pose` id.
    EntityPose {
        id: i32,
        pose: u32,
    },
    /// Vanilla `handleSetCamera`: view the world from entity `id`, which is
    /// the local player's own id when spectating ends.
    SetCamera {
        id: i32,
    },
    /// LivingEntity metadata index 14 (SLEEPING_POS): Some while in a bed.
    /// Vanilla `isSleeping()` is `getSleepingPos().isPresent()`.
    EntitySleepingPos {
        id: i32,
        pos: Option<BlockPos>,
    },
    /// `ClientboundAnimate` action 2: vanilla `handleAnimate` calls
    /// `stopSleepInBed(false, false)`, forcing the sleep counter to 100.
    EntityWakeUp {
        id: i32,
    },
    SheepEatStart {
        id: i32,
    },
    /// Entity event 9: the entity finished using its item (eating complete).
    FinishUseItem {
        id: i32,
    },
    /// Registry/wire variant slot; meaning is per-kind. `kind` is the mob
    /// the emitting arm resolved for, guarding overloaded metadata indices.
    EntityVariant {
        id: i32,
        kind: EntityKind,
        variant: u32,
    },
    WolfShaking {
        id: i32,
        shaking: bool,
    },
    RabbitJump {
        id: i32,
    },
    /// Entity event 63: a sniffer starts digging.
    SnifferDigging {
        id: i32,
    },
    /// Entity event 45: a fox eats the food in its mouth.
    FoxEat {
        id: i32,
    },
    /// Entity events 24 to 28: a player's permission level, 0 to 4.
    PermissionLevel {
        id: i32,
        level: u8,
    },
    /// Entity event 64: an armadillo peeks out of its shell.
    ArmadilloPeek {
        id: i32,
    },
    /// Entity events 58 / 59: a goat starts / stops lowering its head to ram.
    GoatRam {
        id: i32,
        lowering: bool,
    },
    SquidTentacleReset {
        id: i32,
    },
    /// `TextDisplay.DATA_TEXT_ID`, styled.
    DisplayText {
        id: i32,
        spans: Vec<eternal_text::text_span::TextSpan>,
    },
    /// Entity event 4: iron golem punch.
    GolemPunch {
        id: i32,
    },
    /// Entity events 61 and 62 (the warden's tendrils and sonic boom) and 66
    /// (the creaking's shudder).
    MobEvent {
        id: i32,
        event: i8,
    },
    /// Entity events 11 / 34: iron golem flower offer start / stop.
    GolemOfferFlower {
        id: i32,
        offering: bool,
    },
    VillagerData {
        id: i32,
        kind: VillagerKind,
        profession: VillagerProfession,
        level: u32,
    },
    EntityCustomName {
        id: i32,
        name: Option<String>,
        spans: Option<Vec<eternal_text::text_span::TextSpan>>,
    },
    /// Eternal: `Mannequin.DATA_PROFILE`; `None` for one unreadable.
    MannequinProfile {
        id: i32,
        profile: Option<eternal_game::player::head_profile::HeadProfile>,
    },
    /// Eternal: `Mannequin.DATA_DESCRIPTION`; `None` when hidden.
    MannequinDescription {
        id: i32,
        spans: Option<Vec<eternal_text::text_span::TextSpan>>,
    },
    EntitySwing {
        id: i32,
        hand: InteractionHand,
    },
    EntityDamaged {
        id: i32,
        // Eternal: the `damage_type` registry id, for the hurt sound.
        damage_type: u32,
    },
    EntityDied {
        id: i32,
    },
    // Eternal: `ClientboundAnimatePacket`'s critical hit actions.
    CombatHit {
        id: i32,
        magic: bool,
    },
    // Eternal: entity event 60, a mob's death poof.
    DeathPoof {
        id: i32,
    },
    // Eternal: entity event 17, a firework rocket's burst.
    FireworkBurst {
        id: i32,
    },
    // Eternal: `LivingEntity.handleEntityEvent` 47..=52, 65 and 68.
    EquipmentBreak {
        id: i32,
        slot: pomme_item::components::EquipmentSlot,
    },
    HurtAnimation {
        id: i32,
        yaw: f32,
    },
    ItemPickedUp {
        item_id: i32,
        collector_id: i32,
        amount: i32,
    },
    PlayerLogin {
        entity_id: i32,
        hardcore: bool,
        show_death_screen: bool,
        online_mode: bool,
    },
    SecureChatEnforced {
        enforced: bool,
    },
    PlayerScore {
        entity_id: i32,
        score: i32,
    },
    PlayerAbsorption {
        entity_id: i32,
        absorption: f32,
    },
    /// Vanilla `handleRespawn`: a fresh `LocalPlayer` is built, restoring old
    /// entity data / attribute modifiers only per the packet's keep flags.
    PlayerRespawned {
        keep_entity_data: bool,
        keep_attribute_modifiers: bool,
    },
    PlayerDied {
        player_id: i32,
        message: String,
    },
    ResourcePackPush {
        id: uuid::Uuid,
        url: String,
        hash: String,
        required: bool,
        /// The server's message for the prompt.
        prompt: Option<eternal_text::chat_component::Component>,
    },
    ResourcePackPop {
        id: Option<uuid::Uuid>,
    },
    /// The server re-entered the configuration phase (a proxy transfer);
    /// world-scoped state resets like vanilla's `clearClientLevel`.
    Reconfiguring,
    /// Eternal: the server sent `transfer`; the app drops this connection
    /// and joins `host:port` with these cookies.
    Transfer {
        host: String,
        port: u16,
        cookies: cookies::Cookies,
    },
    Disconnected {
        reason: String,
    },
    PlayerInfoUpdate {
        actions: pomme_protocol::player_info::Actions,
        entries: Vec<eternal_game::player::tab_list::PlayerInfoEntry>,
    },
    PlayerInfoRemove {
        uuids: Vec<uuid::Uuid>,
    },
    TabListHeaderFooter {
        header: Vec<eternal_text::text_span::TextSpan>,
        footer: Vec<eternal_text::text_span::TextSpan>,
    },
}

/// The client information pomme reports. The configuration and game phases
/// send the same record, and 1.20.1 sends it in the game phase only, so all
/// three sites share this. Vanilla `Options.buildPlayerInformation`.
pub fn client_information(
    view_distance: u8,
    chat_options: eternal_game::client_options::ChatOptions,
    skin: eternal_game::client_options::SkinOptions,
) -> pomme_protocol::serverbound::ClientInformation {
    pomme_protocol::serverbound::ClientInformation {
        // Eternal: the chosen language, which servers may answer in.
        language: eternal_text::lang::language(),
        view_distance,
        chat_visibility: match chat_options.visibility {
            eternal_game::client_options::ChatVisibilitySetting::Full => 0,
            eternal_game::client_options::ChatVisibilitySetting::System => 1,
            eternal_game::client_options::ChatVisibilitySetting::Hidden => 2,
        },
        chat_colors: chat_options.colors,
        model_customisation: skin.model_parts(),
        main_hand: u32::from(skin.main_hand_right),
        text_filtering_enabled: false,
        allows_listing: true,
        particle_status: u32::from(PARTICLE_STATUS.load(std::sync::atomic::Ordering::Relaxed)),
    }
}

/// Eternal: the particles option (vanilla `ParticleStatus`: 0 All,
/// 1 Decreased, 2 Minimal), sent in [`client_information`] as vanilla's
/// `Options.buildPlayerInformation` does.
static PARTICLE_STATUS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Sets the particles option; true when it changed, so the client
/// information goes out again.
pub fn set_particle_status(status: u8) -> bool {
    PARTICLE_STATUS.swap(status.min(2), std::sync::atomic::Ordering::Relaxed) != status.min(2)
}

/// The `minecraft:brand` payload pomme announces itself with. Sent from the
/// configuration phase, or the game phase on versions without one.
pub fn brand_payload() -> Vec<u8> {
    let mut out = Vec::new();
    pomme_protocol::wire::write_utf(&mut out, "eternal-client");
    out
}
