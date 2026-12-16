use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Add;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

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
use crate::attribute::{AttributeInstance, AttributeKind, AttributeMap};
use crate::audio::minecart::{MinecartSound, RidingMinecartSound};
use crate::dirs::DataDirs;
use crate::discord::DiscordPresence;
pub use crate::display_mode::DisplayMode;
use crate::entity::components::{LookDirection, Position, Velocity};
use crate::entity::minecart::is_minecart;
pub(crate) use crate::net::chat::accepted_player_chat_tag;
use crate::net::connection::ConnectionHandle;
use crate::net::{DimensionInfo, NetworkEvent};
use crate::physics::movement;
use crate::player::LocalPlayer;
use crate::player::skin::{self, SkinData};
use crate::player::tab_list::{PlayerChatValidation, TabList};
use crate::renderer::Renderer;
use crate::renderer::chunk::mesh_source::MeshSource;
use crate::renderer::chunk::occlusion_graph::Update as VisUpdate;
use crate::resources::ResourceManager;
use crate::resources::managers::ReloadableResourceManager;
use crate::resources::pack_resources::{FileResourcesSupplier, PackType};
use crate::resources::packs::{
    BuiltinRepositorySource, FolderRepositorySource, Pack, PackEnablementConfig, PackId,
    PackLocationInfo, PackPosition, PackRepository, PhysicalPack, RegisteredRepositorySource,
    ServerPackRequest, SymlinkPolicy, ThemeSpecification, download_server_pack, pack_url,
};
use crate::ui::common::HeadProfile;
use crate::ui::menu::{
    CREDITS_KEY_CTRL_L, CREDITS_KEY_CTRL_R, CREDITS_KEY_SPACE, CREDITS_KEY_UP, MainMenu, MenuInput,
    PanoramaTheme,
};
use crate::ui::pack_prompt::PackPrompt;
use crate::ui::server_list::{JoinedServer, ServerPackStatus};
use crate::ui::text::InlineObject;
use crate::user::UserData;
use crate::world::block::block_registry::BlockDefinitions;
use crate::world::block_entity::PotWobble;
use crate::world::chunk::ChunkStore;
use crate::world::environment::EnvironmentProbe;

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
mod server_packs;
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
    handle: std::thread::JoinHandle<crate::renderer::PreparedResources>,
    follow: ReloadFollowUp,
}

enum ReloadFollowUp {
    /// A pack toggle or refresh from the options screens.
    Selection,
    /// A server pack: the status goes out only after the swap, as vanilla's.
    ServerPack(uuid::Uuid),
}

type PackDownloadResult = Result<std::path::PathBuf, crate::resources::packs::PackDownloadError>;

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
        frames: crate::ui::object_glyph::SpriteFrames,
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
    pub plugins: crate::plugins::PluginHost,
    /// Eternal: Zoom (`crate::zoom`), built in.
    pub zoom: crate::zoom::Zoom,
    pub presence: Option<DiscordPresence>,
    /// Eternal: whether the presence has been started once (it starts when
    /// first enabled), and what it should show.
    presence_tried: bool,
    pub discord_state: crate::discord::PresenceState,
    /// Eternal: the singleplayer world's name, for the presence.
    pub presence_world: String,
    pub display_mode: DisplayMode,
    display_mode_override: Option<DisplayMode>,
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
    completed_resource_packs: Vec<crate::resources::packs::Pack>,
    completed_server_resource_ids: HashSet<PackId>,
    resource_completion_revision: u64,
    asset_reload_revision: u64,
    server_resource_ids: HashMap<uuid::Uuid, PackId>,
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
    pub(crate) pending_transfer: Option<(String, u16, crate::net::cookies::Cookies)>,
    server_pack_queue: VecDeque<ServerPackRequest>,
    /// Vanilla `ClientCommonPacketListenerImpl.serverData`; `None` in a world.
    joined_server: Option<JoinedServer>,
    pack_prompt_status: PackPromptStatus,
    pub audio: crate::audio::AudioEngine,
    pub tick_accumulator: f32,
    pub time_tick_accumulator: f32,
    /// Ticks the loading screen handed to the game phase: the join tick, which
    /// sent `player_loaded`, and the rest of its frame's.
    pub carried_ticks: u32,
    menu_dpad: RepeatStepper,
    /// When the window lost OS focus, for pause-on-lost-focus (vanilla
    /// `pauseIfInactive`); `None` while focused.
    pub unfocused_since: Option<Instant>,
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

        crate::net::protocol_hint::init(&data_dirs.game_dir); // Eternal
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

        let audio = crate::audio::AudioEngine::new(&resources, menu.category_volumes());
        let (player_skin_tx, player_skin_rx) = crossbeam_channel::unbounded();
        let (head_tx, head_rx) = crossbeam_channel::unbounded();

        let mut core = Self {
            plugins: crate::plugins::PluginHost::default(),
            zoom: crate::zoom::Zoom::load(&data_dirs.game_dir),
            user,
            presence,
            presence_tried: false,
            discord_state: crate::discord::PresenceState::Loading,
            presence_world: String::new(),
            display_mode,
            display_mode_override: None,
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
            deferred_quick_play: None,
            pause_on_lost_focus: true,
            test_window: false,
            mouse_grabbed: false,
            os_grab_stale: false,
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
mod tests {
    use super::{
        CHUNK_PACKET_BUDGET, CursorOp, DeathRoute, HeadProfile, MENU_REPEAT_DELAY,
        MENU_REPEAT_INTERVAL, RepeatStepper, accepted_player_chat_tag, cursor_step, death_route,
        player_input_state, resolve_corrected_look, resolve_head_profile,
        resolve_player_position_correction, serverbound_player_input,
        sync_living_attribute_mirrors, sync_player_attribute_mirrors, sync_respawn_attributes,
    };
    use crate::app::input::{InputState, gamepad_movement_axes};
    use crate::attribute::{
        AttributeKind, AttributeMap, AttributeModifier, AttributeModifierOperation,
        AttributeSnapshot,
    };
    use crate::entity::components::{LookDirection, Position, Velocity};
    use crate::net::chat_security::SignedChatBody;
    use crate::player::tab_list::{PlayerInfoEntry, TabList};
    use crate::player::{LocalPlayer, valid_player_name};
    use crate::ui::chat::ChatMessageTag;

    fn tab_list_with(uuid: uuid::Uuid, name: &str, textures: Option<&str>) -> TabList {
        let mut tab_list = TabList::new();
        tab_list.apply_update(
            &pomme_protocol::player_info::Actions {
                add_player: true,
                ..Default::default()
            },
            &[PlayerInfoEntry {
                uuid,
                name: name.to_owned(),
                textures: textures.map(str::to_owned),
                game_mode: 0,
                listed: true,
                latency: 0,
                display_name: None,
                list_order: 0,
                chat_session: None,
            }],
        );
        tab_list
    }

    #[test]
    fn packets_wait_only_on_a_frame_that_owes_no_tick() {
        use crate::app::TICK_RATE;
        let spent = CHUNK_PACKET_BUDGET;
        assert!(!super::defer_packets(spent / 2, 0.0));
        assert!(super::defer_packets(spent, 0.9 * TICK_RATE));
        assert!(!super::defer_packets(spent, TICK_RATE));
        assert!(!super::defer_packets(spent * 10, 3.0 * TICK_RATE));
    }

    #[test]
    fn the_fov_follows_the_movement_speed_attribute() {
        let mut player = LocalPlayer::new();
        assert_eq!(super::compute_fov_modifier(&player, None, 1.0), 1.0);
        player.set_sprinting(true);
        assert!((super::compute_fov_modifier(&player, None, 1.0) - 1.15).abs() < 1.0e-6);
        // A server that raises the walking speed with the attribute's base
        // leaves the ratio, and the FOV, where it was.
        player.set_sprinting(false);
        player.walk_speed = 0.2;
        player
            .attributes
            .apply_snapshot(&crate::attribute::AttributeSnapshot {
                attribute: AttributeKind::MovementSpeed,
                base: f64::from(0.2_f32),
                modifiers: Vec::new(),
            });
        assert_eq!(super::compute_fov_modifier(&player, None, 1.0), 1.0);
        // `walkingSpeed` 0 skips the term rather than dividing by it.
        player.walk_speed = 0.0;
        assert_eq!(super::compute_fov_modifier(&player, None, 1.0), 1.0);
    }

    /// A drawn bow narrows the FOV by up to 15% over its first second.
    #[test]
    fn drawing_a_bow_narrows_the_fov() {
        let player = LocalPlayer::new();
        let fov = |ticks| super::compute_fov_modifier(&player, Some(ticks), 1.0);
        assert!((fov(10) - (1.0 - 0.25 * 0.15)).abs() < 1.0e-6);
        assert!((fov(40) - 0.85).abs() < 1.0e-6);
        assert!((super::compute_fov_modifier(&player, Some(40), 0.0) - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn a_player_goes_by_the_name_it_spawned_with() {
        use pomme_registry::builtin::EntityKind;

        let uuid = uuid::Uuid::from_u128(7);
        let mut npc = crate::entity::LivingEntity::new(
            EntityKind::Player,
            Default::default(),
            Default::default(),
            uuid,
        );
        // Without one it reads the tab list, and its UUID outside it.
        let listed = tab_list_with(uuid, "Listed", None);
        assert_eq!(npc.scoreboard_name(&listed), "Listed");
        assert_eq!(npc.scoreboard_name(&TabList::new()), uuid.to_string());
        // The name outlives the entry, and a rename in the list.
        npc.profile_name = Some("Npc".into());
        assert_eq!(npc.scoreboard_name(&TabList::new()), "Npc");
        assert_eq!(npc.scoreboard_name(&listed), "Npc");
    }

    #[test]
    fn a_login_or_another_dimension_starts_a_new_level() {
        let (overworld, nether) = ("minecraft:overworld", "minecraft:the_nether");
        // A proxy moving the player to another server logs them in again.
        assert!(super::starts_new_level(true, overworld, overworld));
        assert!(super::starts_new_level(false, overworld, nether));
        // A respawn after dying keeps the level and what is in it.
        assert!(!super::starts_new_level(false, overworld, overworld));
    }

    #[test]
    fn player_names_follow_the_codec_rules() {
        assert!(valid_player_name("Dinnerbone"));
        assert!(valid_player_name("a_1234567890_bcd"));
        // 17 characters, a space, a control character and a non-ASCII one.
        assert!(!valid_player_name("a_1234567890_bcde"));
        assert!(!valid_player_name("two words"));
        assert!(!valid_player_name("tab	here"));
        assert!(!valid_player_name("héllo"));
    }

    #[test]
    fn profiles_resolve_like_resolvable_profile() {
        let uuid = uuid::Uuid::from_u128(1);
        let tab_list = tab_list_with(uuid, "Alex", Some("packed"));

        // Dynamic: one of name/id and no properties, so the tab list answers
        // first — by name, ignoring case.
        let by_name = HeadProfile {
            id: None,
            name: Some("alex".to_owned()),
            textures: None,
            patch_texture: None,
        };
        assert!(!by_name.is_static());
        let resolved = resolve_head_profile(by_name, &tab_list);
        assert_eq!(resolved.id, Some(uuid));
        assert_eq!(resolved.textures.as_deref(), Some("packed"));

        let by_id = HeadProfile {
            id: Some(uuid),
            name: None,
            textures: None,
            patch_texture: None,
        };
        assert_eq!(
            resolve_head_profile(by_id, &tab_list).textures.as_deref(),
            Some("packed")
        );

        // A name nobody in the list has keeps its own identity for the
        // Mojang lookup.
        let stranger = HeadProfile {
            id: None,
            name: Some("Notch".to_owned()),
            textures: None,
            patch_texture: None,
        };
        assert_eq!(resolve_head_profile(stranger.clone(), &tab_list), stranger);

        // Static: both, neither, or properties present, and never resolved.
        let both = HeadProfile {
            id: Some(uuid),
            name: Some("Alex".to_owned()),
            textures: None,
            patch_texture: None,
        };
        assert!(both.is_static());
        assert_eq!(resolve_head_profile(both.clone(), &tab_list), both);
        assert!(
            HeadProfile {
                id: None,
                name: None,
                textures: None,
                patch_texture: None,
            }
            .is_static()
        );
        assert!(
            HeadProfile {
                id: None,
                name: Some("Alex".to_owned()),
                textures: Some("packed".to_owned()),
                patch_texture: None,
            }
            .is_static()
        );
    }

    /// Total steps from holding `dir` for `seconds` at a fixed frame time.
    fn held_steps(dir: i32, seconds: f32, dt: f32) -> i32 {
        let mut stepper = RepeatStepper::default();
        let mut total = 0;
        let mut elapsed = 0.0;
        while elapsed < seconds {
            total += stepper.step(dir, dt);
            elapsed += dt;
        }
        total
    }

    #[test]
    fn dpad_press_steps_once_then_waits_for_the_repeat_delay() {
        let dt = 1.0 / 60.0;
        // Only the press itself until the delay is up, then repeats.
        assert_eq!(held_steps(1, MENU_REPEAT_DELAY - dt, dt), 1);
        assert!(held_steps(1, MENU_REPEAT_DELAY + MENU_REPEAT_INTERVAL * 2.0, dt) > 1);
    }

    /// The regression this guards: reading the DPad as level state stepped
    /// once per rendered frame, so a second of holding gave 60 steps at 60fps
    /// and 300 at 300fps. Sampling a fixed repeat at different frame times
    /// still lands a step either side of a boundary, hence the tolerance.
    #[test]
    fn dpad_repeat_rate_does_not_depend_on_the_framerate() {
        // One press plus a second minus the delay, repeating at the interval.
        let expected = 1 + ((1.0 - MENU_REPEAT_DELAY) / MENU_REPEAT_INTERVAL) as i32;
        for dt in [1.0 / 30.0, 1.0 / 60.0, 1.0 / 144.0, 1.0 / 300.0] {
            let steps = held_steps(1, 1.0, dt);
            assert!(
                (steps - expected).abs() <= 1,
                "{steps} steps in a second at dt {dt}, expected about {expected}"
            );
        }
    }

    #[test]
    fn releasing_re_arms_the_delay_and_a_flip_steps_immediately() {
        let dt = 1.0 / 60.0;
        let mut stepper = RepeatStepper::default();
        assert_eq!(stepper.step(1, dt), 1);
        assert_eq!(stepper.step(0, dt), 0);
        assert_eq!(stepper.step(1, dt), 1);
        // Right to Left with no neutral frame between.
        assert_eq!(stepper.step(-1, dt), -1);
        assert_eq!(stepper.step(-1, dt), 0);
    }

    #[test]
    fn controller_packet_directions_match_physical_stick_direction() {
        let input = InputState::released();

        let right_state =
            player_input_state(&input, gamepad_movement_axes(glam::vec2(1.0, 0.0)), false);
        let right = serverbound_player_input(&right_state);
        assert!(right.right);
        assert!(!right.left);

        let left_state =
            player_input_state(&input, gamepad_movement_axes(glam::vec2(-1.0, 0.0)), false);
        let left = serverbound_player_input(&left_state);
        assert!(left.left);
        assert!(!left.right);

        let forward_right_state =
            player_input_state(&input, gamepad_movement_axes(glam::vec2(0.8, 0.8)), false);
        let forward_right = serverbound_player_input(&forward_right_state);
        assert!(forward_right.forward);
        assert!(forward_right.right);
        assert!(!forward_right.backward);
        assert!(!forward_right.left);
    }

    #[test]
    fn cursor_never_grabs_while_unfocused() {
        assert_eq!(
            cursor_step(false, false, true, false),
            (CursorOp::Keep, false, false)
        );
        assert_eq!(
            cursor_step(true, true, true, false),
            (CursorOp::Keep, true, true)
        );
    }

    #[test]
    fn cursor_calls_are_idempotent() {
        assert_eq!(
            cursor_step(false, false, false, true),
            (CursorOp::Keep, false, false)
        );
        assert_eq!(
            cursor_step(true, false, true, true),
            (CursorOp::Keep, true, false)
        );
    }

    #[test]
    fn cursor_centers_once_on_grabbed_to_released() {
        let (op, grabbed, stale) = cursor_step(true, false, false, true);
        assert_eq!(op, CursorOp::Release { center: true });
        assert_eq!(
            cursor_step(grabbed, stale, false, true),
            (CursorOp::Keep, false, false)
        );
    }

    #[test]
    fn stale_cursor_reissues_without_warping_a_free_cursor() {
        // Refocus while gameplay holds the grab: the WM may have dropped the
        // lock, so it is re-locked.
        assert_eq!(
            cursor_step(true, true, true, true),
            (CursorOp::Grab, true, false)
        );
        // Refocus on a screen: the release is re-issued without a warp.
        assert_eq!(
            cursor_step(false, true, false, true),
            (CursorOp::Release { center: false }, false, false)
        );
    }

    #[test]
    fn death_route_follows_show_death_screen() {
        assert_eq!(death_route(true), DeathRoute::ShowDeathScreen);
        assert_eq!(death_route(false), DeathRoute::Respawn);
    }

    fn chat_body() -> SignedChatBody {
        SignedChatBody {
            content: "hello".to_owned(),
            timestamp_ms: 1_000,
            salt: 0,
            last_seen: Vec::new(),
            message_index: 0,
            decorated_content: Box::new(crate::chat_component::Component::text("hello")),
            decorated_signed_content: Box::new(crate::chat_component::Component::text("hello")),
            modified_style: true,
            fully_filtered: false,
        }
    }

    #[test]
    fn integrated_server_own_chat_is_always_secure() {
        let body = chat_body();
        let bindings = crate::app::input::KeyBindings::default();
        let expired_now = 1_000 + 8 * 60 * 1000;
        assert_eq!(
            accepted_player_chat_tag(true, false, &body, expired_now, false, &bindings),
            None
        );
        assert_eq!(
            accepted_player_chat_tag(true, true, &body, expired_now, false, &bindings),
            None
        );
        assert_eq!(
            accepted_player_chat_tag(true, true, &body, 1_001, true, &bindings),
            None
        );

        assert_eq!(
            accepted_player_chat_tag(false, false, &body, 1_001, false, &bindings),
            Some(ChatMessageTag::NotSecure)
        );
        assert_eq!(
            accepted_player_chat_tag(false, true, &body, expired_now, false, &bindings),
            Some(ChatMessageTag::NotSecure)
        );
        assert_eq!(
            accepted_player_chat_tag(false, true, &body, 1_001, true, &bindings),
            Some(ChatMessageTag::Modified {
                original: "hello".to_owned(),
            })
        );
    }

    #[test]
    fn correction_pitch_clamps_before_entity_setter_modulo() {
        let current = LookDirection::new(30.0, 80.0);

        let absolute = resolve_corrected_look(current, 720.0, 360.0, false, false);
        assert_eq!(absolute.y_rot_deg(), 720.0);
        assert_eq!(absolute.x_rot_deg(), 90.0);

        let relative = resolve_corrected_look(current, 400.0, 50.0, true, true);
        assert_eq!(relative.y_rot_deg(), 430.0);
        assert_eq!(relative.x_rot_deg(), 90.0);
    }

    #[test]
    fn mounted_player_position_correction_is_acknowledged_without_local_application() {
        use pomme_protocol::entity::{PositionMoveRotation, Relative};

        let mut player = LocalPlayer::new();
        player.position = Position::new(1.0, 2.0, 3.0);
        player.prev_position = Position::new(0.5, 1.5, 2.5);
        player.velocity = Velocity::new(0.1, 0.2, 0.3);
        player.look_dir = LookDirection::new(10.0, 20.0);
        player.prev_look_dir = LookDirection::new(5.0, 15.0);

        let change = PositionMoveRotation {
            position: glam::DVec3::new(100.0, 200.0, 300.0),
            delta: glam::DVec3::new(1.0, 2.0, 3.0),
            y_rot: 90.0,
            x_rot: 45.0,
        };
        let relative = Relative::default();

        let unmounted = resolve_player_position_correction(&player, &change, &relative, false)
            .expect("unmounted correction applies");
        assert_eq!(unmounted.position, Position::new(100.0, 200.0, 300.0));
        assert_eq!(unmounted.velocity, Velocity::new(1.0, 2.0, 3.0));
        assert_eq!(unmounted.look_dir, LookDirection::new(90.0, 45.0));

        assert!(
            resolve_player_position_correction(&player, &change, &relative, true).is_none(),
            "vanilla mounted clients acknowledge the teleport but keep current local PosRot"
        );
    }

    #[test]
    fn player_input_packet_uses_physical_sprint_key_state() {
        let input = InputState::released();
        let pressed = serverbound_player_input(&player_input_state(&input, glam::Vec2::ZERO, true));
        let released =
            serverbound_player_input(&player_input_state(&input, glam::Vec2::ZERO, false));
        assert!(pressed.sprint);
        assert!(!released.sprint);
    }

    #[test]
    fn max_health_updates_clamp_current_health() {
        let mut attributes = AttributeMap::player();
        let (mut health, mut max_health, mut camera_distance) = (18.0, 20.0, 4.0);
        let mut set_max_health = |base, dirty: bool| {
            assert!(attributes.apply_snapshot(&AttributeSnapshot {
                attribute: AttributeKind::MaxHealth,
                base,
                modifiers: vec![],
            }));
            sync_living_attribute_mirrors(
                &attributes,
                &mut health,
                &mut max_health,
                &mut camera_distance,
                |_| dirty,
            );
            (health, max_health)
        };
        assert_eq!(set_max_health(10.0, false), (18.0, 10.0));
        assert_eq!(set_max_health(10.0, true), (10.0, 10.0));
        assert_eq!(set_max_health(30.0, true), (10.0, 30.0));
    }

    #[test]
    fn respawn_sync_applies_attributes_after_player_reset() {
        let mut player = LocalPlayer::new();
        assert!(player.attributes.apply_snapshot(&AttributeSnapshot {
            attribute: AttributeKind::Armor,
            base: 6.0,
            modifiers: vec![AttributeModifier {
                id: "minecraft:test_armor".into(),
                amount: 2.0,
                operation: AttributeModifierOperation::Value,
            }],
        }));
        assert!(player.attributes.apply_snapshot(&AttributeSnapshot {
            attribute: AttributeKind::MaxHealth,
            base: 10.0,
            modifiers: vec![AttributeModifier {
                id: "minecraft:test_health".into(),
                amount: 4.0,
                operation: AttributeModifierOperation::Value,
            }],
        }));

        player.reset_for_respawn(false);
        sync_respawn_attributes(&mut player, true);
        assert_eq!(player.armor, 8);
        assert_eq!(player.max_health, 14.0);
        assert_eq!(player.health, 14.0);

        player.reset_for_respawn(false);
        sync_respawn_attributes(&mut player, false);
        assert_eq!(player.armor, 6);
        assert_eq!(player.max_health, 10.0);
        assert_eq!(player.health, 10.0);
    }

    #[test]
    fn max_absorption_update_clamps_absorption() {
        let mut player = LocalPlayer::new();
        player.absorption = 8.0;
        assert!(player.attributes.apply_snapshot(&AttributeSnapshot {
            attribute: AttributeKind::MaxAbsorption,
            base: 4.0,
            modifiers: vec![],
        }));
        sync_player_attribute_mirrors(&mut player, |_| false);
        assert_eq!(player.absorption, 8.0);
        sync_player_attribute_mirrors(&mut player, |kind| kind == AttributeKind::MaxAbsorption);
        assert_eq!(player.absorption, 4.0);
    }

    #[test]
    fn chunk_detail_off_keeps_every_column_at_full_detail() {
        use crate::position::ChunkPos;
        let player = ChunkPos::new(0, 0);
        let far = ChunkPos::new(100, -100);
        assert_eq!(super::chunk_lod(far, player, 8), 2);
        assert_eq!(
            super::chunk_lod(far, player, crate::ui::menu::CHUNK_DETAIL_OFF),
            0
        );
    }
}
