use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Add;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use eternal_audio::minecart::{MinecartSound, RidingMinecartSound};
use eternal_client_core::ui::menu::{
    CREDITS_KEY_CTRL_L, CREDITS_KEY_CTRL_R, CREDITS_KEY_SPACE, CREDITS_KEY_UP, MainMenu, MenuInput,
    PanoramaTheme,
};
use eternal_client_core::ui::pack_prompt::PackPrompt;
use eternal_client_core::ui::server_list::{JoinedServer, ServerPackStatus};
use eternal_client_services::dirs::DataDirs;
use eternal_client_services::discord::DiscordPresence;
use eternal_core::attribute::{AttributeInstance, AttributeKind, AttributeMap};
use eternal_core::components::{LookDirection, Position, Velocity};
use eternal_core::entity_kinds::is_minecart;
use eternal_game::physics::movement;
use eternal_game::player::LocalPlayer;
use eternal_game::player::head_profile::HeadProfile;
use eternal_game::player::skin::{self, SkinData};
use eternal_game::player::tab_list::{PlayerChatValidation, TabList};
use eternal_game::user::UserData;
use eternal_game::world::block::block_registry::BlockDefinitions;
use eternal_game::world::block_entity::PotWobble;
use eternal_game::world::chunk::ChunkStore;
use eternal_game::world::environment::EnvironmentProbe;
use eternal_net_client::net::connection::ConnectionHandle;
use eternal_net_client::net::{DimensionInfo, NetworkEvent};
use eternal_render::renderer::Renderer;
use eternal_resources::ResourceManager;
use eternal_resources::managers::ReloadableResourceManager;
use eternal_resources::pack_resources::{FileResourcesSupplier, PackType};
use eternal_resources::packs::{
    BuiltinRepositorySource, FolderRepositorySource, Pack, PackEnablementConfig, PackId,
    PackLocationInfo, PackPosition, PackRepository, PhysicalPack, RegisteredRepositorySource,
    ServerPackRequest, SymlinkPolicy, ThemeSpecification, download_server_pack, pack_url,
};
use eternal_terrain::chunk::mesh_source::MeshSource;
use eternal_terrain::chunk::occlusion_graph::Update as VisUpdate;
use eternal_text::text_span::InlineObject;
use glam::{FloatExt, dvec3};
use pomme_protocol::serverbound::{
    ClientCommand, GamePacket, Input, InteractionHand, MoveFlags, PlayerCommand, ResourcePackAction,
};
use pomme_registry::builtin::{BlockEntityKind, EntityKind, ItemKind};
use winit::keyboard::KeyCode;
use winit::window::{CursorGrabMode, Window};

use crate::app::input::{Action, InputState, STICK_MOVEMENT_THRESHOLD};
use crate::app::level_load::ReadyInputs;
use crate::app::phases::in_game::{GameState, root_vehicle};
use crate::app::phases::{ConnectionPhase, Gfx};
use crate::app::{POSITION_SEND_INTERVAL, POSITION_THRESHOLD_SQ};
pub use crate::display_mode::DisplayMode;
pub(crate) use crate::net::chat::accepted_player_chat_tag;

mod world_edits;
#[allow(unused_imports)]
pub use world_edits::*;
mod game_state;
#[allow(unused_imports)]
pub use game_state::*;
mod player_sync;
#[allow(unused_imports)]
pub use player_sync::*;
mod resources;
#[allow(unused_imports)]
pub use resources::*;
mod screens;
#[allow(unused_imports)]
pub use screens::*;
mod skins;
#[allow(unused_imports)]
pub use skins::*;
mod entities;
#[allow(unused_imports)]
pub use entities::*;
pub(crate) mod server_packs;
#[allow(unused_imports)]
pub use server_packs::*;
mod network;
#[allow(unused_imports)]
pub use network::*;
mod ticks;
#[allow(unused_imports)]
pub use ticks::*;
mod sync;
#[allow(unused_imports)]
pub use sync::*;

/// A server pack's status, as `ServerboundResourcePackPacket`.
fn send_pack_status(connection: &ConnectionHandle, id: uuid::Uuid, action: ResourcePackAction) {
    connection.packet_tx.send(GamePacket::ResourcePack {
        id: id.as_u128(),
        action,
    });
}

/// Vanilla `ServerPackManager.PackPromptStatus`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PackPromptStatus {
    Pending,
    Allowed,
    Declined,
}

struct PendingPackDownload {
    id: uuid::Uuid,
    hash: String,
    // A popped, replaced or disconnected pack cannot mount, but keeps the
    // worker slot until it finishes.
    cancelled: bool,
    handle: std::thread::JoinHandle<PackDownloadResult>,
}

/// Eternal: a resource reload whose models and atlas are being built on a
/// worker; the GPU swap and the follow-up run when it lands.
struct PendingReload {
    handle: std::thread::JoinHandle<eternal_render::renderer::PreparedResources>,
    follow: ReloadFollowUp,
    /// Eternal: the packs enabled before it, gone back to if it panics.
    previous: Vec<eternal_resources::packs::PackId>,
}

enum ReloadFollowUp {
    /// A pack toggle or refresh from the options screens.
    Selection,
    /// A server pack: the status goes out only after the swap, as vanilla's.
    ServerPack(uuid::Uuid),
}

type PackDownloadResult = Result<std::path::PathBuf, eternal_resources::packs::PackDownloadError>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum PlayerSkinSource {
    Uuid,
    Textures(String),
    Name(String),
}

/// Fetches the skin a source names; `uuid` is the profile id a `Uuid` source
/// looks up.
async fn fetch_skin(
    source: &PlayerSkinSource,
    uuid: Option<uuid::Uuid>,
) -> Result<SkinData, String> {
    match source {
        PlayerSkinSource::Textures(textures) => {
            skin::fetch_skin_texture_from_profile_property(textures).await
        }
        PlayerSkinSource::Name(name) => skin::fetch_skin_texture_by_name(name).await,
        PlayerSkinSource::Uuid => {
            let uuid = uuid.unwrap_or_default().to_string().replace('-', "");
            skin::fetch_skin_texture(&uuid).await
        }
    }
}

struct PlayerSkinResult {
    uuid: uuid::Uuid,
    source: PlayerSkinSource,
    result: Result<SkinData, String>,
}

enum HeadState {
    Pending,
    Ready {
        hat: Vec<u8>,
        base: Vec<u8>,
        /// The 64x64 skin, which a profiled player head item is drawn with.
        skin: Vec<u8>,
    },
    /// No skin to show: a static profile with no textures, or a lookup that
    /// failed. Cached so it isn't retried (and re-logged) every frame.
    Fallback,
}

struct HeadEntry {
    state: HeadState,
    last_used: Instant,
}

struct HeadResult {
    profile: HeadProfile,
    result: Result<SkinData, String>,
}

/// A glyph the text drew: its tile (or an animated sprite's frames), and when
/// it was last drawn (`PlayerSkinRenderCache.CACHE_DURATION`).
struct InlineObjectEntry {
    content: InlineObjectContent,
    last_used: Instant,
}

enum InlineObjectContent {
    /// A stitched sprite's frames, and the one showing now.
    Sprite {
        frames: eternal_render::renderer::object_glyph::SpriteFrames,
        frame: usize,
    },
    /// A head: the profile whose skin it shows, and its layer.
    Head { profile: HeadProfile, hat: bool },
}

/// Vanilla `PlayerSkinRenderCache.CACHE_DURATION`.
const GLYPH_CACHE_DURATION: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// How long a frame spends on chunk packets before the rest wait for the
/// next.
const CHUNK_PACKET_BUDGET: std::time::Duration = std::time::Duration::from_millis(3);

/// Eternal: how many times [`CHUNK_PACKET_BUDGET`] chunk packets get while
/// the connect or loading screen is up.
const LOADING_BUDGET_SCALE: u32 = 4;

pub struct AppCore {
    pub user: UserData,
    /// Native plugins (Eternal Client).
    pub plugins: eternal_client_core::plugins::PluginHost,
    /// Eternal: Zoom (`eternal_input::zoom`), built in.
    pub zoom: eternal_input::zoom::Zoom,
    pub presence: Option<DiscordPresence>,
    /// Eternal: whether the presence has been started once (it starts when
    /// first enabled), and what it should show.
    presence_tried: bool,
    pub discord_state: eternal_client_services::discord::PresenceState,
    /// Eternal: the singleplayer world's name, for the presence.
    pub presence_world: String,
    pub display_mode: DisplayMode,
    display_mode_override: Option<DisplayMode>,
    /// The full-screen mode the fullscreen key goes back to.
    full_screen_mode: DisplayMode,
    /// The windowed size the window opens at (`--width`/`--height`).
    pub window_size: winit::dpi::LogicalSize<u32>,
    pub input: InputState,
    pub menu: MainMenu,
    pub tokio_rt: Arc<tokio::runtime::Runtime>,
    pub data_dirs: DataDirs,
    pub version: String,
    builtin_resources: BuiltinRepositorySource,
    folder_resources: FolderRepositorySource,
    registered_resources: RegisteredRepositorySource,
    resource_repository: PackRepository,
    resources: ReloadableResourceManager,
    // The active view can advance before GPU refresh fails. Cache eligibility
    // follows this view, not the last completed consumer refresh.
    active_resource_ids: Vec<PackId>,
    active_custom_resource_ids: Vec<PackId>,
    // Unlike the manager's active IDs, these advance only after asset refresh
    // succeeds.
    completed_custom_resource_ids: Vec<PackId>,
    completed_resource_packs: Vec<eternal_resources::packs::Pack>,
    completed_server_resource_ids: HashSet<PackId>,
    resource_completion_revision: u64,
    asset_reload_revision: u64,
    server_resource_ids: HashMap<uuid::Uuid, PackId>,
    /// Eternal: each loaded server pack's SHA-1, so a push of the same pack
    /// again (a proxy's lobby switch) skips the download and reload.
    server_pack_hashes: HashMap<uuid::Uuid, String>,
    pub(crate) block_definitions: Rc<BlockDefinitions>,
    pending_pack_download: Option<PendingPackDownload>,
    // Eternal: see `PendingReload`.
    pending_reload: Option<PendingReload>,
    /// Eternal: pack toggles and reload requests made while a reload was
    /// building, applied together once it lands (no frame waits on it).
    pub(crate) queued_pack_toggles: Vec<(PackId, bool)>,
    pub(crate) reload_queued: bool,
    /// Eternal: the server's `transfer`, taken by the app when it leaves this
    /// connection.
    pub(crate) pending_transfer: Option<(String, u16, eternal_net_client::net::cookies::Cookies)>,
    server_pack_queue: VecDeque<ServerPackRequest>,
    /// Vanilla `ClientCommonPacketListenerImpl.serverData`; `None` in a world.
    joined_server: Option<JoinedServer>,
    pack_prompt_status: PackPromptStatus,
    pub audio: eternal_audio::AudioEngine,
    pub tick_accumulator: f32,
    pub time_tick_accumulator: f32,
    /// Ticks the loading screen handed to the game phase: the join tick, which
    /// sent `player_loaded`, and the rest of its frame's.
    pub carried_ticks: u32,
    menu_dpad: RepeatStepper,
    /// When the window lost OS focus, for pause-on-lost-focus (vanilla
    /// `pauseIfInactive`); `None` while focused.
    pub unfocused_since: Option<Instant>,
    /// Eternal: a sign-in refresh under way ([`Self::tick_session`]), and
    /// when one last started.
    session_refresh: Option<std::sync::mpsc::Receiver<Option<pomme_auth::AuthAccount>>>,
    session_refresh_at: Option<Instant>,
    /// A quick play held back until the required sign-in is done.
    pub deferred_quick_play: Option<crate::app::QuickPlay>,
    /// Vanilla `options.pauseOnLostFocus`.
    pub pause_on_lost_focus: bool,
    /// A test-harness window: it opens without taking focus, and grabbing
    /// leaves the OS cursor alone, so tests run while the desktop is in use.
    pub test_window: bool,
    /// Vanilla `MouseHandler.mouseGrabbed`.
    mouse_grabbed: bool,
    /// The OS grab may no longer match `mouse_grabbed` (the window manager
    /// can drop a lock on focus change), so the next apply re-issues it.
    os_grab_stale: bool,
    /// Eternal: when the OS refused the last grab (X11 just after alt-tab,
    /// another program holding the pointer, a compositor without pointer
    /// constraints); [`Core::retry_cursor_grab`] tries again.
    grab_refused_at: Option<std::time::Instant>,
    player_skin_tx: crossbeam_channel::Sender<PlayerSkinResult>,
    player_skin_rx: crossbeam_channel::Receiver<PlayerSkinResult>,
    requested_player_skins: HashMap<uuid::Uuid, PlayerSkinSource>,
    /// 8x8 RGBA faces of fetched player skins, for the spectator menu's
    /// face atlas (the GPU-side skins keep no CPU pixels).
    player_faces: HashMap<uuid::Uuid, Vec<u8>>,
    player_faces_dirty: bool,
    /// Inline object glyphs (sprites and heads) the text drew recently,
    /// keyed as the text renderer looks them up.
    inline_objects: HashMap<String, InlineObjectEntry>,
    /// Head skins by profile identity, shared by a profile's hat and base
    /// glyphs and kept apart from the entity skin cache.
    player_heads: HashMap<HeadProfile, HeadEntry>,
    /// A head's skin arrived or left, so the renderer's copies need syncing.
    head_skins_dirty: bool,
    /// The skins from the game's assets heads draw (`HeadProfile::asset_skin`),
    /// by texture; `None` when the asset is missing or isn't a 64x64 skin.
    asset_head_skins: HashMap<String, Option<Vec<u8>>>,
    asset_head_skins_stale: bool,
    head_tx: crossbeam_channel::Sender<HeadResult>,
    head_rx: crossbeam_channel::Receiver<HeadResult>,
    /// A packed glyph's pixels changed (a head arrived), so the atlas needs
    /// rebuilding even though its key set is the same.
    inline_atlas_dirty: bool,
    /// Whether player faces are in the atlas as packed.
    player_faces_packed: bool,
    /// The inline-object keys currently packed.
    game_dynamic_atlas_keys: HashSet<String>,
}

/// Folds the credits roll's keys into a `CREDITS_KEY_*` mask. Both control
/// keys count separately in vanilla's `speedupModifiers`, so this can't go
/// through `InputState::ctrl_held`, which folds them into one winit modifier
/// bit.
pub(crate) fn credits_key_mask(mut is_set: impl FnMut(KeyCode) -> bool) -> u8 {
    [
        (KeyCode::ArrowUp, CREDITS_KEY_UP),
        (KeyCode::Space, CREDITS_KEY_SPACE),
        (KeyCode::ControlLeft, CREDITS_KEY_CTRL_L),
        (KeyCode::ControlRight, CREDITS_KEY_CTRL_R),
    ]
    .into_iter()
    .filter(|&(code, _)| is_set(code))
    .map(|(_, bit)| bit)
    .sum()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CursorOp {
    Keep,
    Grab,
    Release { center: bool },
}

/// One `MouseHandler.grabMouse`/`releaseMouse` call as a pure transition over
/// `(mouse_grabbed, os_grab_stale)`. Grabbing needs an active window and is a
/// no-op once grabbed; releasing is a no-op once released and only centers on
/// the grabbed -> released edge. A stale OS grab re-issues either call.
fn cursor_step(grabbed: bool, stale: bool, want: bool, focused: bool) -> (CursorOp, bool, bool) {
    if want {
        if !focused || (grabbed && !stale) {
            return (CursorOp::Keep, grabbed, stale);
        }
        (CursorOp::Grab, true, false)
    } else {
        if !grabbed && !stale {
            return (CursorOp::Keep, grabbed, stale);
        }
        (CursorOp::Release { center: grabbed }, false, false)
    }
}

/// `LocalPlayerResolver`: a `Dynamic` profile resolves through the tab list
/// first (by name, ignoring case), and only then through the Mojang API. A
/// `Static` profile resolves to itself.
fn resolve_head_profile(profile: HeadProfile, tab_list: &TabList) -> HeadProfile {
    if profile.is_static() {
        return profile;
    }
    let found = match (&profile.id, &profile.name) {
        (Some(id), _) => tab_list.players.get(id),
        (None, Some(name)) => tab_list
            .players
            .values()
            .find(|player| player.name.eq_ignore_ascii_case(name)),
        _ => None,
    };
    match found {
        Some(player) => HeadProfile {
            id: Some(player.uuid),
            name: Some(player.name.clone()),
            textures: player.textures.clone(),
            patch_texture: profile.patch_texture.clone(),
        },
        None => profile,
    }
}

impl AppCore {
    pub fn new(
        version: String,
        data_dirs: DataDirs,
        tokio_rt: Arc<tokio::runtime::Runtime>,
        presence: Option<DiscordPresence>,
        user: UserData,
        window_size: winit::dpi::LogicalSize<u32>,
    ) -> Self {
        let pack_type = PackType::ClientResources;
        let builtin_resources = BuiltinRepositorySource::new(None);
        let folder_resources = FolderRepositorySource::new(Vec::new(), None, pack_type, None);
        let registered_resources = RegisteredRepositorySource::new(pack_type, None);
        let resource_repository = PackRepository::new(vec![
            Box::new(builtin_resources.clone()),
            Box::new(folder_resources.clone()),
            Box::new(registered_resources.clone()),
        ]);
        let resources = ReloadableResourceManager::new(pack_type);

        eternal_net_client::net::protocol_hint::init(&data_dirs.game_dir); // Eternal
        let mut input = InputState::new();
        let menu = MainMenu::new(
            &data_dirs.game_dir,
            data_dirs.bedrock_assets_dir.clone(),
            Arc::clone(&tokio_rt),
            user.username.clone(),
            version.clone(),
            user.access_token.clone(),
            &mut input.key_bindings,
        );

        let display_mode = menu.display_mode;
        // Eternal: the first atlas build draws the LabPBR atlases only when
        // a shader pack will read them; set before it starts, not at join.
        eternal_terrain::chunk::atlas::set_pbr_atlases(menu.active_shader_pack().is_some());

        let audio = eternal_audio::AudioEngine::new(&resources, menu.category_volumes());
        let (player_skin_tx, player_skin_rx) = crossbeam_channel::unbounded();
        let (head_tx, head_rx) = crossbeam_channel::unbounded();

        let mut core = Self {
            plugins: eternal_client_core::plugins::PluginHost::default(),
            zoom: eternal_input::zoom::Zoom::load(&data_dirs.game_dir),
            user,
            presence,
            presence_tried: false,
            discord_state: eternal_client_services::discord::PresenceState::Loading,
            presence_world: String::new(),
            display_mode,
            display_mode_override: None,
            full_screen_mode: match display_mode {
                DisplayMode::Windowed => DisplayMode::Borderless,
                mode => mode,
            },
            window_size,
            input,
            menu,
            tokio_rt,
            data_dirs,
            version,
            builtin_resources,
            folder_resources,
            registered_resources,
            active_resource_ids: resource_repository.enabled_ids().to_vec(),
            active_custom_resource_ids: Vec::new(),
            completed_custom_resource_ids: Vec::new(),
            completed_resource_packs: Vec::new(),
            completed_server_resource_ids: HashSet::new(),
            resource_completion_revision: 0,
            asset_reload_revision: 0,
            server_resource_ids: HashMap::new(),
            server_pack_hashes: HashMap::new(),
            resource_repository,
            resources,
            block_definitions: Rc::new(BlockDefinitions::new()),
            pending_pack_download: None,
            pending_transfer: None,
            server_pack_queue: VecDeque::new(),
            pending_reload: None,
            queued_pack_toggles: Vec::new(),
            reload_queued: false,
            joined_server: None,
            pack_prompt_status: PackPromptStatus::Pending,
            audio,
            tick_accumulator: 0.0,
            time_tick_accumulator: 0.0,
            carried_ticks: 0,
            menu_dpad: RepeatStepper::default(),
            unfocused_since: None,
            session_refresh: None,
            session_refresh_at: None,
            deferred_quick_play: None,
            pause_on_lost_focus: true,
            test_window: false,
            mouse_grabbed: false,
            os_grab_stale: false,
            grab_refused_at: None,
            player_skin_tx,
            player_skin_rx,
            requested_player_skins: HashMap::new(),
            player_faces: HashMap::new(),
            player_faces_dirty: false,
            inline_objects: HashMap::new(),
            player_heads: HashMap::new(),
            head_skins_dirty: false,
            asset_head_skins: HashMap::new(),
            asset_head_skins_stale: false,
            head_tx,
            head_rx,
            inline_atlas_dirty: false,
            player_faces_packed: false,
            game_dynamic_atlas_keys: HashSet::new(),
        };
        core.configure_resources();
        core
    }
}

#[cfg(test)]
mod tests;
