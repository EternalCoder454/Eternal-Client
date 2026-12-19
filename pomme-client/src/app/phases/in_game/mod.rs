use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use eternal_audio::{CATEGORY_AMBIENT, CATEGORY_PLAYERS, SoundRef};
use eternal_bake::item_model::{DisplayContext, ItemContext};
use eternal_bake::model::CardinalLightType;
use eternal_client_core::benchmark::{
    BenchMode, Benchmark, BenchmarkResult, ChunkLoadBench, ChunkLoadResult, ChunkLoadStep,
    UploadHandle, UploadStatus, upload_result,
};
use eternal_client_core::ui::chat::{ChatState, ChatUiAction};
use eternal_client_core::ui::death::{self, DeathAction};
use eternal_client_core::ui::debug_entries::{self, DebugColumns, DebugEntryInput};
use eternal_client_core::ui::pause::{self, PauseAction, PauseScreen};
use eternal_client_core::ui::{common, hud};
use eternal_core::components::{LookDirection, Position};
use eternal_core::entity_kinds::is_minecart;
use eternal_game::entity::dimensions::EntityDimensions;
use eternal_game::entity::light::entity_light;
use eternal_game::entity::{
    EntityStore, ItemEntityStore, LivingEntity, is_container_entity, is_living_mob, lerp_angle,
    living_entity_dimensions,
};
use eternal_game::particle::ServerParticleKind;
use eternal_game::player::interaction::{
    HANDS, HitResult, InteractionHand, InteractionState, send_use_swing,
};
use eternal_game::player::inventory::held_stack;
use eternal_game::player::menu_click::{BundleClick, ContainerKind};
use eternal_game::player::tab_list::TabList;
use eternal_game::player::{LocalPlayer, is_spectator};
use eternal_game::world::block::block_registry::{BlockDefinitions, BlockRegistry};
use eternal_game::world::block_entity_anim::BlockEntityAnimStore;
use eternal_game::world::chunk::{ChunkStore, WorldLight};
use eternal_game::world::tick_rate::TickRateManager;
use eternal_models::entity_model::{lerp, triangle_wave};
use eternal_net_client::net::connection::ConnectionHandle;
use eternal_render::renderer::pipelines::entity_renderer::{
    BodyLayers, CatData, DragonData, EntityRenderInfo, EquineData, FallFlyingPose, KindData,
    MAX_OVERLAYS, NO_OVERLAY, PackShadow, Tack, WHITE_TINT, WolfData, armor_render_infos,
    dye_color_tint, jeb_sheep_tint, standing_eye_height, wool_color_tint,
};
use eternal_render::renderer::pipelines::entity_shadow::{ShadowCaster, ShadowScene};
use eternal_render::renderer::pipelines::lightmap::LightmapInfo;
use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, TooltipLine};
use eternal_render::renderer::pipelines::post_effect::PostEffect;
use eternal_render::renderer::pipelines::shaderpack::PackWorld;
use eternal_render::renderer::pipelines::sign_text::{SignFace, SignRenderInfo};
use eternal_render::renderer::{Renderer, SkyState};
use eternal_resources::managers::ResourceManager;
use eternal_terrain::chunk::block_lighter::{self, LightLevels};
use eternal_terrain::chunk::buffer::section_bit;
use eternal_terrain::chunk::mesh_columns::MeshColumns;
use eternal_terrain::chunk::mesh_source::MeshSource;
use eternal_terrain::chunk::mesher::{BiomeClimate, ChunkMeshData, MeshDispatcher};
use eternal_terrain::chunk::occlusion_graph::{self, ChunkMasks, section_mask};
use eternal_terrain::distant::gpu::View as DistantView;
use eternal_world::block::BedDirection;
use eternal_world::position::{BlockPos, ChunkPos};
use glam::{DVec3, FloatExt as _, Mat4, dvec3};
use pomme_item::components::EquipmentSlot;
use pomme_item::{ItemStack, ItemStackData};
use pomme_protocol::serverbound::{ContainerClick, GamePacket};
use pomme_registry::builtin::{EntityKind, ItemKind};
use uuid::Uuid;

use crate::app::core::{AppCore, PlayerInputState, credits_key_mask};
use crate::app::input::{Action, InputKey, KeyBindings};
use crate::app::level_load::LevelLoadTracker;
use crate::app::phases::{Gfx, spawner};
use crate::app::{TICK_RATE, input};

mod state;
#[allow(unused_imports)]
pub use state::*;
mod server_ui;
#[allow(unused_imports)]
pub use server_ui::*;
mod chunk_load;
#[allow(unused_imports)]
pub use chunk_load::*;
mod containers;
#[allow(unused_imports)]
pub use containers::*;
mod view;
#[allow(unused_imports)]
pub use view::*;
mod ticks;
#[allow(unused_imports)]
pub use ticks::*;
mod screens;
#[allow(unused_imports)]
pub use screens::*;
mod update;
#[allow(unused_imports)]
pub use update::*;
mod item_renders;
#[allow(unused_imports)]
pub use item_renders::*;
mod render_extras;
#[allow(unused_imports)]
pub use render_extras::*;
mod entity_extras;
#[allow(unused_imports)]
pub use entity_extras::*;
mod mob_anims;
#[allow(unused_imports)]
pub use mob_anims::*;

/// The F3 "Mesh gate" line: among in-frustum columns, the sections drawn and
/// those skipped as occluded (the per-section occlusion win). Kept as each
/// walk lands and as columns unload, so F3 doesn't walk every column per
/// frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshGate {
    pub visible: u32,
    pub hidden: u32,
}

impl MeshGate {
    /// An in-frustum column's share: its `mask` out of `sections`.
    fn column(mask: u32, sections: u32) -> Self {
        let visible = mask.count_ones();
        Self {
            visible,
            hidden: sections.saturating_sub(visible),
        }
    }

    fn add(&mut self, mask: u32, sections: u32) {
        let column = Self::column(mask, sections);
        self.visible += column.visible;
        self.hidden += column.hidden;
    }

    /// Takes back what [`Self::add`] counted for the same column.
    pub(crate) fn remove(&mut self, mask: u32, sections: u32) {
        let column = Self::column(mask, sections);
        self.visible -= column.visible;
        self.hidden -= column.hidden;
    }
}

/// Which screen a server-opened container renders as.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContainerScreen {
    CraftingTable,
    Furnace(eternal_client_core::ui::furnace::FurnaceVariant),
    Chest {
        rows: u8,
    },
    ShulkerBox,
    Anvil,
    Enchantment,
    Hopper,
    Dispenser,
    BrewingStand,
    Crafter,
    Smithing,
    Stonecutter,
    Merchant,
    // Eternal: `ui/workstation.rs` and `ui/mount.rs`.
    Beacon,
    Grindstone,
    Loom,
    CartographyTable,
    /// A horse, donkey, mule, llama, camel or nautilus inventory, opened by
    /// `mount_screen_open`.
    Mount {
        columns: u8,
        entity: pomme_registry::builtin::EntityKind,
    },
}

impl ContainerScreen {
    /// The click-prediction menu kind backing this screen, without the
    /// synced data some slots read (see [`OpenContainer::click_kind`]).
    pub fn click_kind(self) -> ContainerKind<'static> {
        match self {
            Self::CraftingTable => ContainerKind::CraftingTable,
            Self::Furnace(_) => ContainerKind::Furnace,
            Self::Chest { rows } => ContainerKind::Chest { rows },
            Self::ShulkerBox => ContainerKind::ShulkerBox,
            Self::Anvil => ContainerKind::Anvil,
            Self::Enchantment => ContainerKind::Enchantment,
            Self::Hopper => ContainerKind::Hopper,
            Self::Dispenser => ContainerKind::Dispenser,
            Self::BrewingStand => ContainerKind::BrewingStand(None),
            Self::Crafter => ContainerKind::Crafter { disabled: 0 },
            Self::Smithing => ContainerKind::Smithing(None),
            Self::Stonecutter => ContainerKind::Stonecutter(None),
            Self::Merchant => ContainerKind::Merchant,
            Self::Beacon => ContainerKind::Beacon,
            Self::Grindstone => ContainerKind::Grindstone,
            Self::Loom => ContainerKind::Loom,
            Self::CartographyTable => ContainerKind::CartographyTable,
            Self::Mount { columns, entity } => ContainerKind::Mount { columns, entity },
        }
    }
}

/// A server-opened container screen.
pub struct OpenContainer {
    pub id: i32,
    pub title: String,
    #[cfg(feature = "test-harness")]
    pub menu: pomme_registry::builtin::MenuKind,
    pub screen: ContainerScreen,
    /// Menu slots in container indices; `inv_slots()` are backed by the
    /// player inventory.
    pub slots: Vec<pomme_item::ItemStack>,
    /// The menu's data values (`ClientboundContainerSetData`), e.g. furnace
    /// lit/cook progress or the anvil repair cost. Vanilla data slots are
    /// shorts; the enchanting table uses all 10 (costs, seed, clues) with -1
    /// sentinels, so values are kept sign-extended.
    pub data: [i16; 10],
    /// The anvil rename field's state; Some only for the anvil screen.
    pub anvil: Option<eternal_client_core::ui::anvil::AnvilState>,
    /// The book animation's state; Some only for the enchantment screen.
    pub enchant: Option<eternal_client_core::ui::enchantment::EnchantState>,
    /// The cycling slot icons; Some only for the smithing screen.
    pub smithing: Option<eternal_client_core::ui::smithing::SmithingState>,
    /// The scroll and the input's recipes; Some only for the stonecutter
    /// screen.
    pub stonecutter: Option<eternal_client_core::ui::stonecutter::StonecutterState>,
    /// The trades, scroll and selection; Some only for the merchant screen.
    pub merchant: Option<eternal_game::trade::MerchantState>,
    /// Eternal: the pattern scroll; Some only for the loom screen.
    pub loom: Option<eternal_client_core::ui::workstation::LoomState>,
    /// Eternal: the picked effects; Some only for the beacon screen.
    pub beacon: Option<eternal_client_core::ui::workstation::BeaconState>,
    /// Eternal: the mount whose inventory this is, or -1.
    pub mount_entity: i32,
    /// This menu's latest server state id, echoed in container clicks.
    pub state_id: u32,
}

impl OpenContainer {
    /// The container slots backed by the player inventory; container slot `i`
    /// in them maps to player inventory slot `i - start + 9`.
    fn inv_slots(&self) -> std::ops::Range<usize> {
        let kind = self.screen.click_kind();
        kind.inv_start()..kind.inv_end()
    }

    /// The click-prediction menu, with the crafter's disabled slots read from
    /// the menu data and the brewing stand's rules from `recipes`.
    pub fn click_kind<'a>(
        &self,
        recipes: &'a eternal_game::recipe::RecipeBookState,
    ) -> ContainerKind<'a> {
        match self.screen {
            ContainerScreen::Crafter => ContainerKind::Crafter {
                disabled: eternal_client_core::ui::crafter::disabled_slots(&self.data),
            },
            ContainerScreen::BrewingStand => ContainerKind::BrewingStand(Some(recipes)),
            ContainerScreen::Smithing => ContainerKind::Smithing(Some(recipes)),
            ContainerScreen::Stonecutter => ContainerKind::Stonecutter(Some(recipes)),
            screen => screen.click_kind(),
        }
    }
}

pub struct GameState {
    pub chunk_store: ChunkStore,
    /// The light thread (vanilla `LevelLightEngine`, run off the game
    /// thread); recreated with the chunk store on dimension changes, polled
    /// once per frame.
    pub light_engine: eternal_world::light::LightWorker,
    /// Set by [`Self::update_light`] when chunk-load light marked columns
    /// dirty; consumed by the visibility refresh as its new-loads signal.
    pub pending_load_rescan: bool,
    /// Eternal: bumped by every change to the loaded blocks, light or
    /// biomes (each one either remeshes or loads/unloads a column), so
    /// per-frame work that reads the world near the camera, like the
    /// weather columns, can be kept until it moves.
    pub world_revision: u64,
    pub entity_store: EntityStore,
    /// Last server position for every spawned entity, including entity kinds
    /// Pomme does not otherwise render. Used by packet-driven entity-bound
    /// sounds.
    pub entity_positions: HashMap<i32, Position>,
    /// The kind of every spawned entity, for vehicles outside the living
    /// store.
    pub entity_kinds: HashMap<i32, EntityKind>,
    /// Entity ids whose shared `DATA_SILENT` flag is currently true.
    pub silent_entities: HashSet<i32>,
    /// The local player's playing `ElytraOnPlayerSoundInstance`s.
    pub elytra_winds: Vec<eternal_audio::elytra_wind::ElytraWind>,
    /// Each minecart's rumble, by entity id.
    pub minecart_sounds: HashMap<i32, eternal_audio::minecart::MinecartSound>,
    /// The inside rumbles of the cart the local player rides.
    pub riding_minecart_sounds: Vec<eternal_audio::minecart::RidingMinecartSound>,
    pub position_set: bool,
    /// Vanilla `ClientPacketListener.levelLoadTracker`: present from login or
    /// respawn until the level is ready and `player_loaded` has been sent.
    pub level_load: Option<LevelLoadTracker>,
    /// Vanilla `ClientPacketListener.clientLoaded`. While false, the local
    /// player doesn't tick and sends no movement.
    pub client_loaded: bool,
    pub player: LocalPlayer,
    /// Bubble index the pop sound last played for, so each pop fires once.
    pub last_bubble_pop_sound_played: i32,
    pub biome_climate: Arc<HashMap<u32, BiomeClimate>>,
    /// The biome registry's names by id, built when a shader pack needs them.
    pack_biome_names: Arc<[String]>,
    pub player_walk_pos: f32,
    pub player_walk_speed: f32,
    pub player_prev_walk_speed: f32,
    pub mesh_dispatcher: MeshDispatcher,
    /// Every chunk seen, kept to draw past the loaded ones.
    pub(crate) distant: eternal_terrain::distant::worker::DistantTerrain,
    /// Eternal: which world of the server `distant` keeps its terrain for.
    pub(crate) world_key: eternal_terrain::distant::world_key::WorldTracker,
    /// Columns with blocks changed since `distant` took them, taken again
    /// on the way out.
    pub edited_columns: HashSet<ChunkPos>,
    /// Whether the server is this process, which the pause menu labels.
    pub singleplayer: bool,
    pub paused: bool,
    pub dead: bool,
    pub death_screen_open: bool,
    /// Vanilla `WinScreen`, open after leaving the End.
    pub win_screen: Option<eternal_client_core::ui::win_screen::WinScreen>,
    pub show_death_screen: bool,
    pub hardcore: bool,
    /// The login packet's `onlineMode`: the tab list shows player heads.
    pub online_mode: bool,
    pub death_message: String,
    pub death_screen_ticks: u32,
    pub death_confirm: bool,
    pub death_confirm_ticks: u32,
    pub respawn_sent: bool,
    pub inventory_open: bool,
    pub creative_inventory_open: bool,
    /// The creative screen opened and has yet to hear of the inventory:
    /// vanilla's `addSlotListener` in its `init`.
    creative_listener_added: bool,
    pub creative_state: eternal_client_core::ui::creative_inventory::CreativeState,
    /// The inventory menu's (container 0) latest server state id, echoed in
    /// container clicks; an open container keeps its own.
    pub inventory_state_id: u32,
    /// Carried (cursor) stack for container screens, driven by the server.
    pub cursor_item: pomme_item::ItemStack,
    /// The server-opened container screen (crafting table), if any.
    pub open_container: Option<OpenContainer>,
    /// Which container menu was open last frame (0 = survival inventory), to
    /// detect the close transition and send a container-close packet.
    pub container_was_open: Option<i32>,
    /// Active survival click-drag (button + slots covered), if any.
    pub inv_drag: Option<(eternal_game::player::click::QuickCraftKind, Vec<u16>)>,
    /// Last survival left click (slot, time) for double-click detection.
    pub inv_last_click: Option<(u16, Instant)>,
    /// The container screen's hand cursor is up.
    pub screen_pointer: bool,
    /// The selected entry of a bundle in (menu id, slot). Vanilla keeps it on
    /// the stack but never sends it, so a server update of the slot drops it.
    pub bundle_selection: Option<(i32, u16, i32)>,
    /// The slot the container screen hovered last frame (menu id, slot, and
    /// whether it held a bundle), for vanilla `onStopHovering`.
    pub bundle_hovered: Option<(i32, u16, bool)>,
    /// `BundleMouseActions`' `ScrollWheelHandler` accumulators (x, y).
    pub bundle_scroll: (f32, f32),
    /// Server registries, for hashing predicted container clicks.
    pub registries: Arc<eternal_game::net::registry_holder::RegistryHolder>,
    /// Session metadata and state bindings to the app-owned block definitions.
    pub(crate) block_registry: BlockRegistry,
    /// Per-session recipe book, recipe container, ghost placement, and item
    /// tags.
    pub recipe_book: eternal_game::recipe::RecipeBookState,
    /// The painting variants `#minecraft:placeable` lists, by registry id.
    pub placeable_paintings: Vec<i32>,
    pub recipe_book_ui: eternal_client_core::ui::recipe_book::RecipeBookUiState,
    pub chat: ChatState,
    pub server_dialog: Option<eternal_client_core::ui::server_dialog::ServerDialogState>,
    pub pack_prompt: Option<eternal_client_core::ui::pack_prompt::PackPrompt>,
    pub sign_editor: Option<eternal_client_core::ui::sign_edit::SignEditState>,
    /// Eternal: a book or lectern screen; see `phases::book`.
    pub book_screen: Option<crate::app::phases::book::BookScreen>,
    /// Eternal: the configuration phase's code of conduct prompt.
    pub code_of_conduct: Option<eternal_client_core::ui::code_of_conduct::CodeOfConduct>,
    pub server_links: Vec<eternal_game::dialog::ServerLink>,
    pub dialog_registry: Arc<eternal_game::dialog::DialogRegistry>,
    /// The connection is in the configuration phase (the join, or a
    /// reconfiguration), where dialogs can't run commands.
    pub configuring: bool,
    /// UI actions that request vanilla STOP_SLEEPING on the next update pass.
    pub stop_sleeping_requested: bool,
    pub command_tree: Option<Arc<eternal_net::commands::CommandTree>>,
    pub tab_list: TabList,
    pub server_enforces_secure_chat: bool,
    /// Locator bar waypoints tracked by the server.
    pub waypoints: eternal_game::world::waypoints::WaypointMap,
    /// Vanilla `Hud.toolHighlightTimer` / `lastToolHighlight` (see
    /// `tick_tool_highlight`).
    pub tool_highlight_timer: u32,
    pub last_tool_highlight: pomme_item::ItemStack,
    pub action_bar: Option<(Vec<eternal_text::text_span::TextSpan>, u64)>,
    pub title: eternal_client_core::ui::title::TitleState,
    pub scoreboard: eternal_game::scoreboard::Scoreboard,
    pub boss_bars: eternal_client_core::ui::boss_bar::BossBarState,
    pub toasts: eternal_client_core::ui::toast::ToastState,
    /// Eternal: the Advancements and Statistics screens' state.
    pub progress: eternal_client_core::ui::progress::ProgressState,
    pub subtitles: eternal_client_core::ui::subtitles::SubtitleOverlayState,
    /// Client tick counter (vanilla `player.tickCount`).
    pub tick_count: u64,
    /// Eternal: each entity's name tag text, worked out once a tick.
    pub name_tag_memo: foldhash::HashMap<i32, NameTagMemo>,
    /// Eternal: each nearby column's sign positions, with the block
    /// entity stamp they were listed at.
    pub sign_columns: foldhash::HashMap<eternal_world::position::ChunkPos, (u64, Vec<BlockPos>)>,
    /// Eternal: each sign's styled faces, with the column stamp and outline
    /// visibility they were styled at.
    pub sign_faces: foldhash::HashMap<
        BlockPos,
        (
            u64,
            bool,
            std::sync::Arc<[eternal_render::renderer::pipelines::sign_text::SignFace; 2]>,
        ),
    >,
    /// Vanilla `Hud.autosaveIndicatorValue` / `lastAutosaveIndicatorValue`;
    /// driven by in-flight screenshot writes (pomme saves no worlds).
    pub saving_indicator_value: f32,
    pub last_saving_indicator_value: f32,
    /// Tick of the last XP progress change; the XP bar outprioritizes the
    /// locator bar for 100 ticks after it (vanilla
    /// `experienceDisplayStartTick`; `i64::MIN` = untouched since (re)spawn,
    /// so the first change after joining never takes priority).
    pub xp_display_start_tick: i64,
    /// Vehicle we are the controlling (first) passenger of, from
    /// `SetPassengers` (vanilla `getControlledVehicle`).
    pub controlled_vehicle_id: Option<i32>,
    /// Vehicle we are any passenger of (vanilla `getVehicle`).
    pub riding_vehicle_id: Option<i32>,
    /// Every vehicle's passengers, in `SetPassengers` order.
    pub vehicle_passengers: HashMap<i32, Vec<i32>>,
    /// The yaw the local player's vehicle turned it by this tick, eased in by
    /// the camera (vanilla's `yRotO` to `yRot`).
    pub rider_yaw_turn: f32,
    /// Smoothed vignette darkness (vanilla `Hud.vignetteBrightness`).
    pub vignette_brightness: f32,
    pub interaction: InteractionState,
    pub world_border: eternal_game::world::border::WorldBorder,
    /// Eternal: filled maps' pictures.
    pub maps: eternal_game::world::map::MapStore,
    pub sky_state: eternal_render::renderer::SkyState,
    pub show_debug: bool,
    pub show_chunk_borders: bool,
    /// Eternal: F3+B entity hitboxes; like vanilla, not persisted.
    pub show_hitboxes: bool,
    /// F1 (vanilla `hideGui`): the HUD, chat, and overlays don't render.
    pub hide_gui: bool,
    /// Eternal: taking the singleplayer world's icon (`world_icon`).
    pub world_icon: crate::app::world_icon::IconState,
    /// A chord fired while F3 was held, so releasing F3 must not toggle the
    /// overlay (vanilla `usedDebugKeyAsModifier`).
    pub f3_chord_consumed: bool,
    /// An overlay input was released while another debug modifier remained
    /// held.
    pub debug_overlay_pending: bool,
    /// Set by F3+A; consumed by `update_game` to re-mesh every loaded chunk.
    pub pending_chunk_reload: bool,
    /// Game mode before the last change (vanilla `previousLocalPlayerMode`),
    /// the F3+N return target.
    pub previous_game_mode: Option<u8>,
    /// The entity a spectator views the world from (vanilla
    /// `Minecraft.cameraEntity`); `None` is the local player.
    pub camera_entity: Option<i32>,
    /// Vanilla `spectatedEntityPostEffect`: the camera entity's view effect.
    pub spectator_effect: Option<PostEffect>,
    /// Vanilla `spectatedEntityEffectActive`, flipped by its toggle key.
    pub spectator_effect_active: bool,
    /// Current dimension identifier (e.g. "minecraft:overworld"), for F3+C.
    pub dimension: String,
    /// Dimension-type `cardinal_light`, which picks the terrain shade table
    /// and the item entity light directions.
    pub cardinal_light: CardinalLightType,
    /// Dimension-type `ambient_light`: 0 in the overworld, 0.1 in the
    /// nether, 0.25 in the end.
    pub ambient_light: f32,
    /// The current dimension's `default_clock`, whose ticks are its day time.
    pub default_clock: Option<String>,
    /// The level is superflat (`ClientLevelData.isFlat`).
    pub flat: bool,
    pub clocks: eternal_game::world::clock::ClientClocks,
    /// The current dimension's environment attribute layers, and the
    /// attributes they resolve to each tick.
    pub environment: eternal_game::world::environment::Environment,
    pub environment_probe: eternal_game::world::environment::EnvironmentProbe,
    /// The biomes around the camera, as of the latest tick.
    pub biome_weights: eternal_game::world::environment::BiomeWeights,
    /// Vanilla `LightmapRenderStateExtractor.blockLightFlicker`.
    pub block_light_flicker: f32,
    /// Vanilla `GameRenderer.darkenWorldAmountO` and `darkenWorldAmount`:
    /// a boss bar's world darkening, last tick and now.
    pub boss_darken: [f32; 2],
    /// The darkness effect's blend factor (`MobEffectInstance.BlendState`),
    /// last tick and now.
    pub darkness_blend: [f32; 2],
    /// Vanilla `LocalPlayer.waterVisionTime`.
    pub water_vision_time: i32,
    /// The reason a server dialog's warning screen disconnected with, which
    /// the next frame leaves the server for.
    pub dialog_disconnect: Option<String>,
    /// Set by the test harness's `deterministic` step.
    pub deterministic: bool,
    /// Set by the test harness's `hold_packets` step: incoming packets wait,
    /// as behind a slow connection.
    pub hold_packets: bool,
    /// Eternal: `bundle_delimiter` batching.
    pub bundle:
        eternal_net_client::net::bundle::BundleAssembler<eternal_net_client::net::NetworkEvent>,
    /// Eternal: what the once-skipped packets left; see `world::server_state`.
    pub server: eternal_game::world::server_state::ServerState,
    /// F3+F4 game-mode switcher overlay, while open.
    pub game_mode_switcher:
        Option<eternal_client_core::ui::game_mode_switcher::GameModeSwitcherState>,
    /// Spectator hotbar menu (vanilla `SpectatorGui`). Not a GUI screen: the
    /// cursor stays grabbed and mouse look stays live while it is open.
    pub spectator: eternal_client_core::ui::spectator_menu::SpectatorGuiState,
    /// Last frame's switcher presence, to re-apply the cursor grab on change.
    switcher_was_open: bool,
    pub last_sent_input: PlayerInputState,
    pub last_sent_pos: Position,
    pub last_sent_look_dir: LookDirection,
    pub last_sent_on_ground: bool,
    pub last_sent_horizontal_collision: bool,
    pub was_sprinting: bool,
    pub position_send_counter: u32,
    pub options_from_game: bool,
    /// The open options screen leaves to the game, not the pause menu:
    /// Debug Options, which replaces any screen it opens over.
    pub options_close_to_game: bool,
    pub last_render_distance: u32,
    pub last_chat_visibility: eternal_game::client_options::ChatVisibilitySetting,
    pub last_chat_colors: bool,
    pub last_skin_options: eternal_game::client_options::SkinOptions,
    /// Whether this connection has sent `ClientInformation` in the game
    /// phase: vanilla's `remoteClientInformation`, null until it has.
    client_information_sent: bool,
    /// Eternal: the particles option changed since the last client
    /// information.
    pub(crate) particles_unsent: bool,
    /// Eternal: when options changed in an open options screen were last
    /// sent, so a dragged slider tells the server a few times a second.
    client_information_live_at: Option<std::time::Instant>,
    pub server_render_distance: u32,
    pub server_simulation_distance: u32,
    pub tick_rate: TickRateManager,
    pub item_entity_store: ItemEntityStore,
    pub non_living_store: eternal_game::entity::non_living::NonLivingStore,
    pub particle_store: eternal_game::particle::ParticleStore,
    pub level_runtime: eternal_game::world::level::LevelRuntime,
    pub block_entity_anim: BlockEntityAnimStore,
    /// Eternal: the block entities to draw, kept per column.
    pub block_entity_renders:
        eternal_client_core::world::block_entity_render::BlockEntityRenderCache,
    /// Eternal: the last frame's entity render list, which the next frame
    /// empties and fills again rather than allocating its own.
    pub entity_render_scratch: Vec<EntityRenderInfo>,
    pub benchmark: Option<Benchmark>,
    pub benchmark_result: Option<BenchmarkResult>,
    /// In-flight/finished upload of the FPS result, while its overlay is shown.
    pub benchmark_upload: Option<UploadHandle>,
    /// Which pause screen is showing (main / benchmark submenu / chunk loader).
    pub pause_screen: PauseScreen,
    /// Eternal: the pause menu's keyboard focus.
    pub pause_focus: eternal_client_core::ui::pause::PauseFocus,
    pub chunk_load_bench: Option<ChunkLoadBench>,
    pub chunk_load_result: Option<ChunkLoadResult>,
    /// Set by Esc while a chunk-load benchmark runs; consumed next frame to
    /// cancel it.
    pub chunk_load_abort: bool,
    /// In-flight/finished upload of the chunk-load result, while its overlay is
    /// shown.
    pub chunk_load_upload: Option<UploadHandle>,
    /// Last frame's `update_game` CPU phase timings, for the chunk-load
    /// benchmark's worst-frame breakdown.
    pub last_update_phases: eternal_client_core::benchmark::UpdatePhases,
    /// Which loaded columns need (re)meshing.
    mesh_columns: MeshColumns,
    /// Eternal: columns a chunk grid resize unloaded, whose meshes the frame
    /// removes as for a column the server forgot.
    pub evicted_columns: Vec<ChunkPos>,
    /// Eternal: the sections drawing translucent quads, resorted as the
    /// camera moves around them.
    translucent_sorts: eternal_terrain::chunk::translucent_sort::TranslucentSorts,
    /// Meshes that didn't fit the frame's staging buffer, sent first next
    /// frame.
    pending_upload: Vec<ChunkMeshData>,
    /// The last walk's in-frustum columns and their visible-section masks, so
    /// an unloading column can leave `mesh_gate`.
    pub in_view_masks: ChunkMasks,
    /// The occlusion walk thread, holding every section's cave-cull
    /// visibility (vanilla `VisibilitySet`) as mesh results report it.
    pub walker: occlusion_graph::Walker,
    /// Per-column bitmask of sections whose mesh is finished and, if it had
    /// any geometry, uploaded — vanilla's "not `UNCOMPILED`", where an empty
    /// mesh counts too. The level load gate waits on the camera's bit.
    /// Eternal: quick-hashed, as every block entity looks it up each frame.
    pub compiled: ChunkMasks,
    /// Highest upload epoch each section's visibility was sent from; mirrors
    /// the buffer's per-section geometry gate so a stale bulk can't re-stale
    /// an edited section's visibility.
    /// Eternal: foldhash, looked up for every section a mesh result brings.
    pub section_vis_epoch: foldhash::HashMap<(ChunkPos, i32), u64>,
    pub mesh_gate: MeshGate,
    pub vis_valid: bool,
    /// Camera 8-block bucket that last triggered an occlusion walk — movement,
    /// not rotation, drives recomputes (vanilla's cadence).
    pub last_vis_cam: (i32, i32, i32),
    /// Whether a walk is in flight; its result is applied a few frames later.
    pub vis_walk_pending: bool,
    /// Bumped when the level is cleared, so an older walk's result is dropped.
    pub vis_generation: u64,
    /// Eternal: raytraced entity culling's per-entity answers.
    pub entity_culler: super::entity_culling::EntityCuller,
    /// Runtime toggle for graph-driven chunk occlusion culling (F3+O). When
    /// off, only frustum culling applies (full masks pushed to the
    /// renderer).
    pub chunk_occlusion_enabled: bool,
    /// Eternal: when the join began, for the "Joined in" log line.
    pub join_started: std::time::Instant,
}

impl Drop for GameState {
    /// The edited columns stay as distant terrain, written to disk as
    /// `distant` drops.
    fn drop(&mut self) {
        self.keep_edited_columns();
    }
}

/// Eternal: whole-world remeshes so far (`remesh_all_columns`), which the
/// harness's `terrain = "kept"` checks none happened since its mark.
pub static MESH_REBUILDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Vanilla `SectionUpdateTracker.hasAllNeighbors`: every column around
/// `column` is loaded with its light applied. `column` itself is asked too:
/// its light arrives with the chunk in vanilla and a moment after it here.
fn neighbourhood_lit(
    chunk_store: &ChunkStore,
    light_engine: &eternal_world::light::LightWorker,
    column: ChunkPos,
) -> bool {
    eternal_world::chunk::column_neighborhood(column)
        .all(|p| chunk_store.get_chunk(&p).is_some() && light_engine.light_on_in_column((p.x, p.z)))
}

/// The bits for several section indices.
pub(crate) fn section_bits(indices: impl IntoIterator<Item = i32>) -> u32 {
    indices
        .into_iter()
        .fold(0u32, |mask, si| mask | section_bit(si))
}

pub enum GameUpdateResult {
    None,
    ManualDisconnect,
    /// The death screen's Title Screen, which skips the server list.
    ExitToTitle,
    Disconnected {
        reason: String,
    },
}

enum ResultKind {
    Fps,
    ChunkLoad,
}

/// Vanilla `LightmapRenderStateExtractor.tick`: the block light's random
/// walk.
fn tick_block_light_flicker(flicker: f32) -> f32 {
    let r = fastrand::f32;
    (flicker + (r() - r()) * r() * r() * 0.1) * 0.9
}

/// How far the clock is between its last tick and the next.
fn sky_partial_tick(core: &AppCore) -> f32 {
    (core.time_tick_accumulator / TICK_RATE).clamp(0.0, 1.0)
}

/// Vanilla `LightmapRenderStateExtractor.extract`, which samples the
/// attribute probe at the frame's partial tick: night vision, the darkness
/// effect's pulse and dimmed gamma, and a boss's world darkening.
/// TODO: the lightning and End flashes.
fn lightmap_info(game: &GameState, brightness: f32, partial_tick: f32) -> LightmapInfo {
    let attributes = game.environment_probe.at(partial_tick);
    let with = |rgb: glam::Vec3, w: f32| rgb.extend(w).to_array();
    let darkness = lerp_pair(game.darkness_blend, partial_tick);
    // `calculateDarknessScale`, at the default Darkness Effect scale of 1.
    let darkness_scale = (0.45 * darkness)
        * ((game.tick_count as f32 - partial_tick) * std::f32::consts::PI * 0.025).cos();
    LightmapInfo {
        block_light_tint: with(attributes.block_light_tint, game.block_light_flicker + 1.4),
        sky_light_color: with(attributes.sky_light_color, attributes.sky_light_factor),
        // `getDarknessGamma`: the darkness effect takes from the gamma.
        ambient_color: with(
            attributes.ambient_light_color,
            (brightness - darkness).max(0.0),
        ),
        night_vision_color: with(
            attributes.night_vision_color,
            night_vision_scale(game, partial_tick),
        ),
        darkness_scale: darkness_scale.max(0.0),
        boss_overlay_world_darkening_factor: lerp_pair(game.boss_darken, partial_tick),
        ..bytemuck::Zeroable::zeroed()
    }
}

fn lerp_pair([previous, now]: [f32; 2], partial_tick: f32) -> f32 {
    previous + (now - previous) * partial_tick
}

/// Vanilla `GameRenderer.getNightVisionScale`: full, then flickering over
/// the last ten seconds.
pub(super) fn night_vision_scale(game: &GameState, partial_tick: f32) -> f32 {
    match game.player.effects.duration("night_vision") {
        None => 0.0,
        Some(ticks) if ticks < 0 || ticks > 200 => 1.0,
        Some(ticks) => {
            0.7 + ((ticks as f32 - partial_tick) * std::f32::consts::PI * 0.2).sin() * 0.3
        }
    }
}

/// Vanilla `GameRenderer.tick`'s boss world darkening and the darkness
/// effect's `BlendState.tick` (its 22-tick blend).
fn tick_screen_effects(game: &mut GameState) {
    let [_, darken] = game.boss_darken;
    let next = if game.boss_bars.iter().any(|bar| bar.flags.darken_screen) {
        (darken + 0.05).min(1.0)
    } else {
        (darken - 0.0125).max(0.0)
    };
    game.boss_darken = [darken, next];
    let [_, blend] = game.darkness_blend;
    let target = if game.player.effects.has("darkness") {
        1.0
    } else {
        0.0
    };
    let step = 1.0 / 22.0;
    let next = if blend < target {
        (blend + step).min(target)
    } else {
        (blend - step).max(target)
    };
    game.darkness_blend = [blend, next];
    // `LocalPlayer.aiStep`: up a tick at a time under water (ten for a
    // spectator), back down ten at a time out of it.
    game.water_vision_time = if game.player.eyes_in_water {
        let step = if eternal_game::player::is_spectator(game.player.game_mode) {
            10
        } else {
            1
        };
        (game.water_vision_time + step).min(600)
    } else {
        (game.water_vision_time - 10).max(0)
    };
}

/// What pulls the frame's fog in or tints it: the fluid at the camera
/// (`Camera.getFluidInCamera`), blindness, darkness, night vision and boss
/// bars.
pub(super) fn fog_effects(
    game: &GameState,
    camera: glam::DVec3,
    partial_tick: f32,
) -> eternal_render::renderer::fog::FogEffects {
    use eternal_render::renderer::fog::{CameraFluid, FogEffects};
    let effects = &game.player.effects;
    let [x, y, z] = camera.floor().as_ivec3().to_array();
    let state = game.chunk_store.get_block_state(x, y, z);
    let fluid = match game.block_registry.block_state_data(state).id() {
        "lava" => CameraFluid::Lava,
        "powder_snow" => CameraFluid::PowderSnow,
        _ => CameraFluid::None,
    };
    FogEffects {
        fluid,
        spectator: eternal_game::player::is_spectator(game.player.game_mode),
        fire_resistant: effects.has("fire_resistance"),
        blindness: effects.duration("blindness").map_or(0.0, |ticks| {
            if ticks < 0 {
                1.0
            } else {
                (ticks as f32 / 20.0).min(1.0)
            }
        }),
        darkness: lerp_pair(game.darkness_blend, partial_tick),
        night_vision: night_vision_scale(game, partial_tick),
        boss_darken: lerp_pair(game.boss_darken, partial_tick),
        boss_fog: game.boss_bars.iter().any(|bar| bar.flags.create_world_fog),
        water_vision: Some(eternal_render::renderer::fog::water_vision(
            game.water_vision_time,
        )),
    }
}

#[cfg(test)]
mod tests;

/// Retain overlay releases until all debug modifiers are up; `None` defers
/// settlement.
fn debug_overlay_release(pending: &mut bool, overlay: bool, modifier_held: bool) -> Option<bool> {
    *pending |= overlay;
    if modifier_held {
        None
    } else {
        Some(std::mem::take(pending))
    }
}

#[cfg(test)]
mod debug_release_tests {
    use winit::keyboard::KeyCode;

    use super::*;
    use crate::app::input::{InputState, KeyBindings};

    #[test]
    fn overlay_release_survives_both_modifier_release_orders() {
        let f3 = InputKey::Keyboard(KeyCode::F3);
        let f6 = InputKey::Keyboard(KeyCode::F6);
        let mut bindings = KeyBindings::default();
        bindings.set(Action::DebugModifier, vec![f3, f6]);
        for order in [[KeyCode::F3, KeyCode::F6], [KeyCode::F6, KeyCode::F3]] {
            let mut input = InputState::released();
            input.set_key_pressed_for_test(KeyCode::F3, true);
            input.set_key_pressed_for_test(KeyCode::F6, true);
            let mut pending = false;
            for (index, code) in order.into_iter().enumerate() {
                input.set_key_pressed_for_test(code, false);
                let result = debug_overlay_release(
                    &mut pending,
                    bindings.matches_key(Action::ToggleOverlay, code),
                    bindings
                        .inputs_for_action(Action::DebugModifier)
                        .any(|key| input.input_pressed(key)),
                );
                assert_eq!(result, if index == 0 { None } else { Some(true) });
            }
            assert!(!pending);
            assert_eq!(
                debug_overlay_release(&mut pending, false, false),
                Some(false)
            );
        }
    }
}

/// `ItemPickupParticle.updatePosition`'s target on collector `id`: halfway
/// up to its eyes. `None` when the client doesn't have it.
pub(crate) fn pickup_target(
    player: &eternal_game::player::LocalPlayer,
    entities: &eternal_game::entity::EntityStore,
    id: i32,
) -> Option<Position> {
    let (feet, eye) = if id == player.entity_id {
        (player.position, player.eye_pos())
    } else {
        let entity = entities.living.get(&id)?;
        (entity.position, entity.eye_position(1.0))
    };
    Some(feet.lerp(eye, 0.5))
}

/// `Entity.getRootVehicle`: the bottom of `id`'s stack, or `id` itself.
pub(crate) fn root_vehicle(vehicle_of: &HashMap<i32, i32>, id: i32) -> i32 {
    vehicle_chain(vehicle_of, id).last().unwrap_or(id)
}

/// The vehicles `id` rides, nearest first, bounded against a malformed loop.
fn vehicle_chain(vehicle_of: &HashMap<i32, i32>, mut id: i32) -> impl Iterator<Item = i32> + '_ {
    std::iter::from_fn(move || {
        id = *vehicle_of.get(&id)?;
        Some(id)
    })
    .take(vehicle_of.len())
}

/// What a projectile can hit this tick (`canBeHitByProjectile`): every
/// alive, pickable entity, with the vehicle it rides at the root.
fn hit_targets(game: &GameState) -> Vec<eternal_game::entity::non_living::HitTarget> {
    use eternal_game::entity::non_living::HitTarget;
    let vehicle_of = game.every_rider_vehicle();
    let root = |id: i32| root_vehicle(&vehicle_of, id);
    let mut targets = Vec::new();
    if !eternal_game::player::is_spectator(game.player.game_mode) && !game.dead {
        targets.push(HitTarget {
            id: game.player.entity_id,
            position: *game.player.position,
            aabb: game.player.bounding_box(),
            root: root(game.player.entity_id),
            is_player: true,
            takes_arrow: false,
        });
    }
    for (&id, e) in &game.entity_store.living {
        let boat = eternal_game::entity::is_boat(e.entity_type);
        if (boat || e.health > 0.0) && e.is_pickable() && !game.tab_list.is_spectator(e) {
            targets.push(HitTarget {
                id,
                position: *e.position,
                aabb: eternal_game::entity::living_entity_aabb(e),
                root: root(id),
                is_player: e.entity_type == EntityKind::Player,
                // `VehicleEntity.hurtClient` and `RemotePlayer.hurtClient`.
                takes_arrow: boat || e.entity_type == EntityKind::Player,
            });
        }
    }
    for (id, e) in game.non_living_store.entities() {
        if e.can_be_hit_by_projectile() {
            targets.push(HitTarget {
                id,
                position: *e.position,
                aabb: e
                    .bounding_box()
                    .unwrap_or_else(|| e.dimensions_box(*e.position)),
                root: root(id),
                is_player: false,
                takes_arrow: e.hurt_client(),
            });
        }
    }
    // `Level.getEntities` lists dragon parts after the section entities.
    for (id, position, aabb) in game.entity_store.dragon_parts() {
        targets.push(HitTarget {
            id,
            position,
            aabb,
            root: root(id),
            is_player: false,
            takes_arrow: false,
        });
    }
    targets
}

/// The non-living entities' client tick, after the item entities'; the ids
/// it discarded.
fn tick_non_living(game: &mut GameState, local_uuid: uuid::Uuid) -> Vec<i32> {
    use eternal_game::entity::non_living::OrbTarget;
    // `ExperienceOrb.followNearbyPlayer` skips spectators.
    let local = (!eternal_game::player::is_spectator(game.player.game_mode)).then(|| OrbTarget {
        id: game.player.entity_id,
        position: *game.player.position,
        eye_height: f64::from(game.player.target_eye_height()),
        dead: game.dead,
    });
    let players: Vec<_> = local
        .into_iter()
        .chain(
            game.entity_store
                .living
                .iter()
                .filter(|(_, e)| {
                    e.entity_type == EntityKind::Player && !game.tab_list.is_spectator(e)
                })
                .map(|(&id, e)| OrbTarget {
                    id,
                    position: *e.position,
                    eye_height: f64::from(e.player_eye_height()),
                    dead: e.health <= 0.0,
                }),
        )
        .collect();
    let player_id = game.player.entity_id;
    let player = eternal_game::entity::non_living::TridentOwner {
        eye: *game.player.eye_pos(),
        is_player: true,
        alive: !game.dead,
        width: f64::from(
            eternal_game::entity::dimensions::EntityDimensions::of(EntityKind::Player).width,
        ),
    };
    let living = &game.entity_store.living;
    let owner_of = |id: i32| {
        if id == player_id {
            return Some(player);
        }
        living
            .get(&id)
            .map(|e| eternal_game::entity::non_living::TridentOwner {
                eye: *e.eye_position(1.0),
                is_player: e.entity_type == EntityKind::Player,
                alive: e.health > 0.0,
                width: f64::from(
                    eternal_game::entity::dimensions::EntityDimensions::of(e.entity_type).width,
                ),
            })
    };
    let local_player = &game.player;
    let entities = &game.entity_store;
    let pickup_target_of = |id: i32| pickup_target(local_player, entities, id);
    let targets = hit_targets(game);
    // Players' scoreboard names, for their teams.
    let player_name = |id: i32| {
        if id == player_id {
            Some(eternal_game::entity::glowing::scoreboard_name(
                &game.tab_list,
                local_uuid,
                Some(local_uuid),
            ))
        } else {
            living.get(&id).map(|e| e.scoreboard_name(&game.tab_list))
        }
    };
    let teams_allow_damage =
        |attacker: i32, target: i32| match (player_name(attacker), player_name(target)) {
            (Some(attacker), Some(target)) => {
                game.scoreboard.teams_allow_damage(&attacker, &target)
            }
            _ => true,
        };
    let world = eternal_game::entity::non_living::TickWorld {
        chunks: &game.chunk_store,
        block_state_table: game.block_registry.block_state_table(),
        tags: game.block_registry.tags(),
        players: &players,
        owner_of: &owner_of,
        pickup_target_of: &pickup_target_of,
        targets: &targets,
        teams_allow_damage: &teams_allow_damage,
    };
    let discarded = game.non_living_store.tick(&world);
    for _ in 0..game.non_living_store.rockets_attached_to(player_id) {
        game.player.firework_boost();
    }
    discarded
}

/// Eternal: the harness keeps the cull stats on, unless
/// `ETERNAL_NO_CULL_STATS` is set (to measure the readback's cost).
#[cfg(feature = "test-harness")]
fn harness_cull_stats() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ETERNAL_NO_CULL_STATS").is_none())
}

#[cfg(not(feature = "test-harness"))]
fn harness_cull_stats() -> bool {
    false
}

/// Vanilla `Minecraft.getSituationalMusic`: the credits on the win screen,
/// the dragon's music under an End boss bar that plays music, else the
/// `audio/background_music` where the player stands (underwater, creative
/// or default).
/// TODO: `audio/music_volume` (the pale garden's silence) and the Music
/// Frequency option.
fn situational_music(game: &GameState) -> Option<eternal_audio::Music> {
    if game.win_screen.is_some() {
        return Some(eternal_audio::Music {
            sound: "minecraft:music.credits".into(),
            min_delay: 0,
            max_delay: 0,
            replace_current: true,
        });
    }
    if game.dimension.as_str() == "minecraft:the_end"
        && game.boss_bars.iter().any(|bar| bar.flags.play_music)
    {
        return Some(eternal_audio::Music::end_boss());
    }
    let feet = game.player.position;
    let [x, y, z] = [feet.x, feet.y, feet.z].map(|c| c.floor() as i32);
    let biome = game.chunk_store.biome_id(x, y, z);
    let creative = eternal_game::player::is_creative(game.player.game_mode) && game.player.may_fly;
    let music = game
        .environment
        .music_at(biome)?
        .select(creative, game.player.eyes_in_water)?;
    Some(eternal_audio::Music {
        sound: music.sound.clone(),
        min_delay: music.min_delay,
        max_delay: music.max_delay,
        replace_current: music.replace_current,
    })
}

/// Eternal: an entity's name tag text for one tick and the inputs it was
/// worked out with (tick, targeted, spectating, GUI hidden); `None` when it
/// shows none.
pub struct NameTagMemo {
    pub key: (u64, bool, bool, bool),
    pub spans: Option<std::sync::Arc<[eternal_text::text_span::TextSpan]>>,
    /// Eternal: a mannequin's description at any distance, shared the same
    /// way.
    pub description: Option<std::sync::Arc<[eternal_text::text_span::TextSpan]>>,
}
