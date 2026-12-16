pub use eternal_models::{block_entity_model, block_entity_model_more}; // Eternal: own crate (2026-12-15)
pub mod boot;
// Eternal: terrain (atlas, chunk meshing and buffers, distant terrain) and
// the render helpers it shares are in eternal-terrain (2026-12-15 crate split).
pub use eternal_terrain::{chunk, custom_anim, distant, packing, util};
pub mod camera;
pub mod dynamic_lights;
pub mod gui; // Eternal
pub mod object_glyph; // Eternal: from the UI (2026-12-15)
pub mod tooltip_scroll; // Eternal: from the UI (2026-12-15)
// Eternal: OptiFine custom animations.
mod gui_item_scratch;
mod held_memo; // Eternal
// Eternal: resource reloads build their CPU half on a worker.
pub mod async_reload;
pub use eternal_models::entity_model;
pub mod pack_status; // Eternal // Eternal
// Eternal: random, emissive and custom entity textures and models.
pub mod fog;
pub mod optifine_entity;
pub mod pipelines;
// Eternal: Entity Distance, Weather Radius and Cloud Range.
pub use eternal_rhi as rhi; // Eternal: its own crate since the 2026-12-15 split
// Eternal: VSync Off, Mailbox or On.
pub use eternal_rhi::vsync_mode;
// Eternal: Render Scale.
mod screenshot;
pub mod view_options;
mod world_scale;
// Eternal: More Culling toggles.
pub mod cull_options;
/// Eternal: the size F2 screenshots draw at (4K UHD) when the window is
/// smaller.
const BIG_SCREENSHOT: [u32; 2] = [3840, 2160];
pub mod shader;

// Eternal: 2 was measured and lost 1% lows; see docs/eternal/rendering.md, "Frames in flight".
pub use eternal_rhi::MAX_FRAMES_IN_FLIGHT;

/// The overworld's ambient haze end (`fog_end_distance`), which distant
/// terrain scales up to its own distance.
const AMBIENT_HAZE_END: f32 = 1024.0;

/// iOS keeps a backgrounded app's view and Metal layer, so its surface
/// outlives a suspend; Android takes the native window away.
const KEEPS_SURFACE_WHEN_SUSPENDED: bool = cfg!(target_os = "ios");

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

pub use async_reload::ResourceInputs;
pub use camera::CloudMode;
use camera::{Camera, CameraUniform};
use chunk::atlas::{AtlasUVMap, TextureAtlas};
use chunk::buffer::{ChunkBufferStore, Layer, View};
use chunk::mesh_source::MeshSource;
use chunk::mesher::ChunkMeshData;
use chunk::moving_blocks::{MovingBlockBuffers, MovingBlockRender};
use eternal_text::font::{FontOptions, FontSources};
use glam::{Mat4, Vec3, dvec3};
pub use pipelines::block_entity::BlockEntityList;
use pipelines::block_entity::BlockEntityPipeline;
use pipelines::block_outline::BlockOutlinePipeline;
use pipelines::block_overlay::BlockOverlayPipeline;
use pipelines::book_preview::BookPreviewPipeline;
use pipelines::chunk::ChunkPipeline;
use pipelines::clouds::CloudPipeline;
use pipelines::entity_outline::EntityOutline;
use pipelines::entity_renderer::{ArmorRenderInfo, DrawTarget, EntityRenderInfo, EntityRenderer};
use pipelines::entity_shadow::{EntityShadowPipeline, ShadowScene};
use pipelines::hand::HandPipeline;
use pipelines::lightmap::{Lightmap, LightmapInfo};
use pipelines::menu_overlay::{
    MenuElement, MenuMesh, MenuOverlayPipeline, PreparedFontAtlas, SpriteId,
};
use pipelines::nameplate::NameplateRenderInfo;
use pipelines::panorama::PanoramaPipeline;
pub use pipelines::particle::{ParticlePipeline, ParticleQuad};
use pipelines::post_effect::{PostEffect, PostEffects};
use pipelines::sign_text::SignRenderInfo;
use pipelines::skin_preview::SkinPreviewPipeline;
pub use pipelines::sky::{SkyPipeline, SkyState};
pub use pipelines::weather::{WeatherColumn, WeatherPipeline};
use pipelines::world_text::{WorldTextPipeline, WorldTextVertices};
use pomme_block::BlockState;
use thiserror::Error;
use winit::dpi::PhysicalSize;
use winit::window::Window;

use crate::entity::components::{LookDirection, Position};
use crate::physics::block_shape::LocalBox;
use crate::player::PlayerModelPart;
use crate::player::skin::{SkinData, fetch_skin_texture};
use crate::position::{BlockPos, ChunkPos};
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::renderer::entity_model::HumanoidArmPose;
use crate::renderer::pipelines::chunk_borders::ChunkBorderPipeline;
use crate::renderer::pipelines::held_item::{HandRenderSelection, HeldHand, PreviewHand, UseAnim};
use crate::renderer::pipelines::item_entity::ItemEntityPipeline;
use crate::resources::ResourceManager;
use crate::world::block::item_model::{DisplayContext, ItemContext, ItemHolder, ItemUse};
use crate::world::block::render_assets::{
    BlockRenderAssets, BlockRenderView, LoadProgress, LoadStage,
};

/// CPU data prepared against a candidate view before it is published, so the
/// GPU half of a reload has nothing left that can fail.
pub struct PreparedResources {
    menu_fonts: PreparedFontAtlas,
    render_assets: BlockRenderAssets,
    model_inputs: crate::world::block::model::ModelInputs,
    atlas: chunk::atlas::AtlasCpu,
}

/// The live atlas's layout, so meshes bake in UVs that match it.
impl MeshSource for Renderer {
    fn shared_render_assets(&self) -> Arc<BlockRenderAssets> {
        Arc::clone(&self.render_assets)
    }

    fn uv_map(&self) -> &AtlasUVMap {
        &self.atlas.uv_map
    }
}

#[derive(Error, Debug)]
pub enum RendererError {
    #[error("failed to initialize GPU context: {0}")]
    Context(#[from] rhi::backend::ContextError),

    #[error("GPU error: {0}")]
    Gpu(#[from] rhi::backend::Error),

    #[error("failed to initialize Minecraft fonts: {0}")]
    Font(String),

    #[error("failed to build the texture atlas: {0}")]
    Atlas(String),
}

/// A frame's overlay meshes, built before its render pass: building stitches
/// glyphs, whose pixels upload first.
struct PreparedMenu {
    /// A leading `EndPortalBackground`, drawn before the rest.
    portal: bool,
    /// The elements before the first blur marker, and whether it blurs in
    /// place.
    pre_blur: Option<(MenuMesh, bool)>,
    /// The rest, below and above the picture-in-picture.
    below: MenuMesh,
    above: MenuMesh,
}

impl PreparedMenu {
    fn new(
        menu: &mut MenuOverlayPipeline,
        elements: &[MenuElement],
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
    ) -> Self {
        let (portal, elements) = match elements.split_first() {
            Some((MenuElement::EndPortalBackground, rest)) => (true, rest),
            _ => (false, elements),
        };
        let blur = elements
            .iter()
            .position(|e| matches!(e, MenuElement::BlurBackground | MenuElement::BlurBackdrop));
        let (pre_blur, rest) = match blur {
            Some(split) => {
                let in_place = matches!(elements[split], MenuElement::BlurBackground);
                let mesh = menu.prepare_mesh(&elements[..split], item_atlas_uvs);
                (Some((mesh, in_place)), &elements[split + 1..])
            }
            None => (None, elements),
        };
        let mut halves = rest.splitn(2, |e| matches!(e, MenuElement::PictureInPicture));
        Self {
            portal,
            pre_blur,
            below: menu.prepare_mesh(halves.next().unwrap_or_default(), item_atlas_uvs),
            above: menu.prepare_mesh(halves.next().unwrap_or_default(), item_atlas_uvs),
        }
    }
}

/// The loading splash: logo, progress bar and status line.
pub fn splash_elements(sw: f32, sh: f32, progress: f32, status: &str) -> Vec<MenuElement> {
    let gs = (sh / 400.0).max(1.0);
    let logo_size = 48.0 * gs;
    let status_size = 8.0 * gs;
    let bar_w = 200.0 * gs;
    let bar_h = 6.0 * gs;
    let bar_border = 1.0 * gs;
    let cx = sw / 2.0;
    let cy = sh / 2.0;

    vec![
        MenuElement::Image {
            x: cx - logo_size / 2.0,
            y: cy - logo_size - 16.0 * gs,
            w: logo_size,
            h: logo_size,
            sprite: SpriteId::PommeLogo,
            tint: [1.0; 4],
        },
        MenuElement::Rect {
            x: cx - bar_w / 2.0 - bar_border,
            y: cy - bar_border,
            w: bar_w + bar_border * 2.0,
            h: bar_h + bar_border * 2.0,
            corner_radius: (bar_h / 2.0 + bar_border),
            color: [0.3, 0.3, 0.3, 0.8],
        },
        MenuElement::Rect {
            x: cx - bar_w / 2.0,
            y: cy,
            w: bar_w * progress,
            h: bar_h,
            corner_radius: bar_h / 2.0,
            color: [0.39, 0.71, 1.0, 1.0],
        },
        MenuElement::Text {
            x: cx,
            y: cy + bar_h + 8.0 * gs,
            text: status.into(),
            scale: status_size,
            color: [0.6, 0.6, 0.6, 0.8],
            centered: true,
        },
    ]
}

#[derive(Clone)]
pub struct PlayerPreview {
    pub rect: [f32; 4],
    pub gui_scale: f32,
    /// Vanilla inventory entity-render size (30 normal inventory, 20 creative
    /// inventory tab).
    pub model_scale: f32,
    pub cursor: (f32, f32),
    pub armor: [Option<ArmorRenderInfo>; 4],
}

/// The enchanting table's 3D book box: where to draw it and the
/// partial-tick-interpolated animation inputs.
#[derive(Clone, Copy)]
pub struct BookPreview {
    pub rect: [f32; 4],
    pub gui_scale: f32,
    pub open: f32,
    pub flip: f32,
}

/// An entity drawn in a GUI box (vanilla `GuiGraphicsExtractor.entity`).
pub struct EntityPreview {
    /// The box, `[x, y, w, h]` in framebuffer pixels, the entity clipped to
    /// it.
    pub rect: [f32; 4],
    /// The entity, posed in the box by its `gui_pose`.
    pub info: EntityRenderInfo,
}

/// An [`EntityPreview`] with its held items resolved: each one's item, arm
/// (right first) and hand transform in the box's space.
struct EntityPreviewDraw {
    preview: EntityPreview,
    hands: Vec<(pipelines::held_item::HeldItemInfo, bool, glam::Mat4)>,
}

/// `PictureInPictureRenderer`'s orthographic box over the whole framebuffer:
/// pixels with y down, z from -1000 to 1000 toward the viewer.
fn gui_view_proj(sw: f32, sh: f32) -> glam::Mat4 {
    glam::Mat4::from_cols(
        glam::Vec4::new(2.0 / sw, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 2.0 / sh, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, -1.0 / 2000.0, 0.0),
        glam::Vec4::new(-1.0, -1.0, 0.5, 1.0),
    )
}

/// A GUI preview box's `[x, y, w, h]` clamped to the swapchain, as the scissor
/// rect its 3D content draws within; None when fully off screen.
fn preview_box_rect(rect: [f32; 4], extent: rhi::Extent) -> Option<rhi::Rect> {
    let x = rect[0].max(0.0) as u32;
    let y = rect[1].max(0.0) as u32;
    let width = (rect[2] as u32).min(extent.width.saturating_sub(x));
    let height = (rect[3] as u32).min(extent.height.saturating_sub(y));
    (width > 0 && height > 0).then_some(rhi::Rect {
        x,
        y,
        width,
        height,
    })
}

// Constructed once per frame and consumed immediately, never stored.
#[allow(clippy::large_enum_variant)]
enum RenderMode<'a> {
    World {
        block_render: BlockRenderView<'a>,
        overlay: Vec<MenuElement>,
        /// The main hand's then the offhand's, as for `held_items`.
        swing_progress: [f32; 2],
        use_anim: [Option<UseAnim>; 2],
        /// The main hand's then the offhand's item.
        held_items: [Option<pipelines::held_item::HeldItemInfo>; 2],
        /// The same items as the inventory's player preview holds them.
        preview_items: Option<[Option<pipelines::held_item::HeldItemInfo>; 2]>,
        /// Whether each hand holds a stack, which shows no arm even when it
        /// draws nothing.
        hands_held: [bool; 2],
        /// Eternal: the map id each hand's stack shows, if it's a map.
        held_maps: [Option<i32>; 2],
        main_hand_right: bool,
        /// The local player's light, for the first-person arm (vanilla
        /// `renderHandsWithItems`).
        hand_light: LightLevels,
        shown_hands: HandRenderSelection,
        player_team_color: Option<u32>,
        render_first_person_hand: bool,
        destroy_info: Vec<(BlockPos, u32, BlockState)>, // Eternal: every breaker's
        /// The targeted block's outline shape and where it sits.
        block_outline: Option<(glam::DVec3, &'static [LocalBox])>,
        show_chunk_borders: bool,
        sky: SkyState,
        shadows: ShadowScene<'a>,
        moving_blocks: &'a [MovingBlockRender],
        entities: &'a [EntityRenderInfo],
        item_entities: &'a [pipelines::item_entity::ItemRenderInfo],
        block_entities: BlockEntityList<'a>,
        particles: &'a [ParticleQuad],
        nameplates: &'a [NameplateRenderInfo],
        signs: &'a [SignRenderInfo],
        weather: &'a [WeatherColumn],
        world_border: &'a crate::world::border::BorderRenderState,
        cloud_mode: CloudMode,
        render_distance: u32,
        /// How far distant terrain draws, in chunks; 0 for none.
        distant_terrain: u32,
        player_preview: Option<PlayerPreview>,
        book_preview: Option<BookPreview>,
        entity_preview: Option<EntityPreviewDraw>,
        eyes_in_water: bool,
    },
    MainMenu {
        scroll: f32,
        elements: Vec<MenuElement>,
        cursor: (f32, f32),
        skin: Option<MenuSkin>,
    },
}

/// Where a menu screen draws the player's rotating skin: its anchor as screen
/// fractions and a size factor.
#[derive(Clone, Copy)]
pub struct MenuSkin {
    pub at: (f32, f32),
    pub scale: f32,
}

#[derive(Default, Clone)]
pub struct RenderTimings {
    /// The GPU's own time per pass, from the frame whose fence signalled
    /// last: what finished before each named stamp.
    pub gpu: Vec<(&'static str, f32)>,
    /// Chunk sections and triangles the last cull drew.
    pub sections: u32,
    pub triangles: u32,
    pub pace_ms: f32,
    /// Encoding a world frame, the shader pack's passes included.
    pub frame_ms: f32,
    pub fence_ms: f32,
    pub acquire_ms: f32,
    pub cull_ms: f32,
    pub draw_ms: f32,
    pub present_ms: f32,
}

/// Distant terrain's GPU state, there only while the option draws: its
/// arenas and pipelines run to several hundred megabytes.
struct Distant {
    buffers: distant::gpu::DistantBuffers,
    pipeline: pipelines::distant::DistantPipeline,
}

pub struct Renderer {
    ctx: rhi::backend::Context,
    swapchain: rhi::backend::Swapchain,
    camera: Camera,

    render_assets: Arc<BlockRenderAssets>,

    chunk_pipeline: ChunkPipeline,
    lightmap: Lightmap,
    hand_pipeline: HandPipeline,
    /// The local player's `PlayerModelPart` mask, for the first-person sleeve.
    skin_parts: u8,
    /// Eternal: each first-person hand's `inverseArmHeight`, main hand first.
    inverse_arm_heights: [f32; 2],
    block_overlay_pipeline: BlockOverlayPipeline,
    block_outline_pipeline: BlockOutlinePipeline,
    /// Eternal: a pack overrides the core lines shader, which hides the
    /// outline of the block the camera is inside.
    core_lines_hide_camera_block: bool,
    sky_pipeline: SkyPipeline,
    panorama_pipeline: PanoramaPipeline,
    menu_pipeline: MenuOverlayPipeline,
    /// The Menu Background Blur option: vanilla's `MenuBlurRadius`.
    menu_blur_radius: u8,
    entity_outline: EntityOutline,
    // Eternal: Render Scale (percent), its upscaler and Upscale Sharpening.
    world_scaler: world_scale::WorldScaler,
    render_scale: u32,
    upscale_sharpening: bool,
    post_effects: PostEffects,
    skin_preview: SkinPreviewPipeline,
    book_preview: BookPreviewPipeline,
    chunk_border_pipeline: ChunkBorderPipeline,
    // Eternal: F3+B entity hitbox lines.
    hitbox_pipeline: ChunkBorderPipeline,
    item_entity_pipeline: ItemEntityPipeline,
    /// Eternal: the local player's hand (0 main, 1 off) holding the rod they
    /// fish with, which draws cast.
    local_fishing_hand: Option<usize>,
    /// Eternal: `misc/enchanted_glint_item`, which the item pipelines bind.
    glint_texture: Option<rhi::backend::Texture>,
    held_item_pipeline: pipelines::held_item::HeldItemPipeline,
    weather_pipeline: WeatherPipeline,
    world_border_pipeline: pipelines::world_border::WorldBorderPipeline,
    custom_geometry_pipeline: pipelines::custom_geometry::CustomGeometryPipeline,
    /// Eternal: filled maps, framed and held.
    map_pipeline: pipelines::map::MapPipeline,
    /// Eternal: the framed maps the next world frame draws.
    map_quads: Vec<pipelines::map::MapQuad>,
    /// Eternal: last frame's framed-map quads, emptied, for the next to fill
    /// (a wall of framed maps is megabytes).
    map_quads_spare: Vec<pipelines::map::MapQuad>,
    /// Eternal: this frame's arms holding a map.
    held_map_arms: Vec<pipelines::held_map::MapArm>,
    /// The next frame's custom geometry and `GameTime`
    /// (`set_custom_geometry`).
    custom_quads: (Vec<pipelines::custom_geometry::CustomQuad>, f32),
    /// The text displays the next world frame draws.
    text_displays: Vec<pipelines::text_display::TextDisplayRenderInfo>,
    particle_pipeline: ParticlePipeline,
    cloud_pipeline: CloudPipeline,
    world_text_pipeline: WorldTextPipeline,
    /// Eternal: this frame's shader pack drew the block-break cracks.
    pack_drew_cracks: bool,
    /// Eternal: the pack's `gbuffers_line` drew this frame's block outline.
    pack_drew_outline: bool,
    /// Eternal: the pack's `gbuffers_clouds` drew this frame's clouds.
    pack_drew_clouds: bool,
    /// Eternal: the world text lists, kept for their room between frames.
    world_text_scratch: WorldTextVertices,
    /// Eternal: what mobs' held and worn items resolve to.
    held_memo: held_memo::HeldMemo,
    /// Eternal: this frame's dynamic lights (`dynamic_lights.rs`).
    dynamic_lights: dynamic_lights::DynamicLights,
    /// Eternal: sign text as last laid out.
    sign_layouts: pipelines::sign_text::SignLayouts,
    gui_item_pipeline: pipelines::gui_item::GuiItemPipeline,
    gui_item_atlas: pipelines::gui_item_atlas::GuiItemAtlas,
    /// Eternal: the GUI item pass's per-frame collections, reused.
    gui_item_scratch: gui_item_scratch::GuiItemScratch,
    /// Force Unicode Font also evens the Auto GUI scale the item atlas is sized
    /// for.
    font_options: FontOptions,

    atlas: TextureAtlas,
    entity_renderer: EntityRenderer,
    entity_shadow_pipeline: EntityShadowPipeline,
    moving_block_buffers: MovingBlockBuffers,
    block_entity_pipeline: BlockEntityPipeline,
    /// The selected shader pack, and its render path once built.
    shader_pack: Option<(
        Arc<crate::shaderpack::ShaderPack>,
        Option<pipelines::shaderpack::PackRenderer>,
    )>,
    /// Eternal: the pack's programs compiling on a worker.
    pack_compile: Option<async_reload::PackCompile>,
    /// Eternal: the pack's `mc_Entity` per block state and the up-face
    /// shade ([`Self::set_pack_block_states`]), for each pack renderer built.
    pack_block_states: Option<Arc<crate::shaderpack::block_ids::PackBlockIds>>,
    /// The pack last asked for, loaded or not, so a broken one isn't retried
    /// every frame.
    shader_pack_selected: Option<std::path::PathBuf>,
    /// Eternal: why the selected pack could not be built, for the shader keys.
    pack_error: Option<String>,
    /// What the selected pack reads about the player's surroundings.
    pack_world: pipelines::shaderpack::PackWorld,
    chunk_buffers: ChunkBufferStore,
    distant: Option<Distant>,
    /// Each drawn column's compiled sections and bottom section, and what the
    /// occlusion graph last showed: the bounds distant terrain starts from
    /// when it turns on.
    distant_columns: HashMap<ChunkPos, (u32, i32)>,
    chunk_visibility: Arc<HashMap<ChunkPos, u32>>,
    frames: rhi::backend::Frames,
    gpu_timer: Option<rhi::backend::GpuTimer>,
    screenshot: screenshot::ScreenshotCapture,
    swapchain_dirty: bool,
    /// The native window is gone (Android backgrounded the app), and with it
    /// the surface and swapchain; nothing renders until `resume`.
    suspended: bool,
    vsync: crate::renderer::vsync_mode::VsyncMode,
    width: u32,
    height: u32,
    last_timings: RenderTimings,
    /// The local player's `DefaultPlayerSkin` index, drawn until their own
    /// skin arrives, and for good without one.
    default_skin: usize,
    /// The player's skin still downloading, applied by the frame it arrives
    /// in.
    pending_skin: Option<(
        uuid::Uuid,
        std::sync::mpsc::Receiver<Result<SkinData, String>>,
    )>,
    /// Eternal: skins and heads no longer drawn, freed once no frame in
    /// flight reads them.
    retired: util::Retired,
}

/// The bar's share for the loading thread; `finish`'s steps fill the rest.
const LOADING_SHARE: f32 = 0.5;

/// A renderer whose block models and atlas images are still loading on
/// another thread, with the GPU context and splash up meanwhile. The app
/// keeps handling window events while it waits, so a slow disk can't make the
/// window hang.
pub struct RendererBoot {
    screen: boot::BootScreen,
    loaded: std::thread::JoinHandle<(BlockRenderAssets, chunk::atlas::AtlasCpu)>,
    model_inputs: Arc<crate::world::block::model::ModelInputs>,
    progress: Arc<LoadProgress>,
    /// The bar as drawn, eased towards `progress` each frame.
    shown: f32,
}

impl RendererBoot {
    /// The loading thread is done, so [`Renderer::finish`] won't wait on it.
    pub fn is_ready(&self) -> bool {
        self.loaded.is_finished()
    }

    /// One splash frame, its bar eased as vanilla `LoadingOverlay` eases it.
    pub fn draw_splash(&mut self) {
        let actual = self.progress.fraction() * LOADING_SHARE;
        self.shown = (self.shown * 0.95 + actual * 0.050000012).clamp(0.0, 1.0);
        let status = match self.progress.stage() {
            LoadStage::Textures => "Building texture atlas...",
            _ => "Loading block models...",
        };
        let _ = self.screen.draw(self.shown, status);
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), RendererError> {
        self.screen.resize(width, height)
    }
}

/// The local player's held stacks and what their item models read.
struct PlayerHands<'a> {
    stacks: &'a [Option<pomme_item::ItemStackData>; 2],
    uses: [Option<ItemUse>; 2],
    main_hand_right: bool,
    team_color: Option<u32>,
}

/// Vanilla blocks whose `getVisualShape` is empty (`TransparentBlock`:
/// glass of every kind and copper grates; `IronBarsBlock`: panes and bars;
/// powder snow), which the third-person camera passes through.
fn camera_passes_through(id: &str) -> bool {
    matches!(id, "glass" | "tinted_glass" | "powder_snow")
        || id.ends_with("_stained_glass")
        || id.ends_with("copper_grate")
        || id.ends_with("glass_pane")
        || id.ends_with("_bars")
}

/// A stack in a living entity's hand, seen in third person.
// TODO: the holder's use.
fn third_person_context(right_arm: bool) -> ItemContext {
    let holder = Some(ItemHolder::RIGHT_HANDED);
    ItemContext::new(DisplayContext::hand(false, right_arm), holder)
}

/// The item model the chest block display borrows.
const CHEST_MESH: &str = "chest";

impl Renderer {
    /// Brings up the GPU and the splash, and starts loading the block models
    /// and atlas images on another thread; [`Self::finish`] builds the rest.
    pub fn begin(
        window: &Window,
        resources: &dyn ResourceManager,
        font_sources: FontSources<'_>,
        use_vanilla_cache: bool,
        cache_dir: &Path,
        vsync: vsync_mode::VsyncMode,
    ) -> Result<RendererBoot, RendererError> {
        // The first frame goes up before the resource scans below.
        let mut screen = boot::BootScreen::new(window, resources, font_sources, vsync)?;
        let _ = screen.draw(0.0, "Loading block models...");
        let model_inputs = Arc::new(
            crate::world::block::model::ModelInputs::prepare(resources).map_err(|error| {
                RendererError::Atlas(format!("prepare model resources: {error}"))
            })?,
        );
        let atlas_inputs = chunk::atlas::AtlasInputs::prepare(resources)
            .map_err(|error| RendererError::Atlas(format!("prepare texture resources: {error}")))?;
        let progress = Arc::new(LoadProgress::default());
        let loaded = {
            let model_inputs = Arc::clone(&model_inputs);
            let cache_dir = cache_dir.to_path_buf();
            let progress = Arc::clone(&progress);
            std::thread::spawn(move || {
                let render_assets = BlockRenderAssets::load(
                    &model_inputs,
                    Some(&cache_dir),
                    use_vanilla_cache,
                    Some(&progress),
                );
                let (texture_names, generated_item_textures) =
                    chunk::atlas::atlas_texture_names(&render_assets);
                let atlas = TextureAtlas::build_cpu(
                    &atlas_inputs,
                    &texture_names,
                    &generated_item_textures,
                    Some(&progress),
                );
                (render_assets, atlas)
            })
        };

        let mut boot = RendererBoot {
            screen,
            loaded,
            model_inputs,
            progress,
            shown: 0.0,
        };
        boot.draw_splash();
        Ok(boot)
    }

    /// The renderer `boot` started, waiting for its loading thread if it isn't
    /// done yet.
    pub fn finish(
        boot: RendererBoot,
        font_sources: FontSources<'_>,
        game_dir: &Path,
    ) -> Result<Self, RendererError> {
        let FontSources {
            resources,
            options: font_options,
        } = font_sources;
        let RendererBoot {
            screen,
            loaded,
            model_inputs,
            ..
        } = boot;
        let vsync = screen.vsync();
        let boot::BootParts {
            ctx,
            swapchain: swapchain_state,
            mut frames,
            menu: mut menu_pipeline,
        } = screen.into_parts();
        // The swapchain may pick the surface's `current_extent` rather than the
        // requested size; track that actual extent so layout matches rendering.
        let swapchain_extent = swapchain_state.extent;

        let sw = swapchain_extent.width as f32;
        let sh = swapchain_extent.height as f32;

        let mut splash = |menu: &mut MenuOverlayPipeline, progress: f32, status: &str| {
            let _ = Self::render_splash(
                &ctx,
                &swapchain_state,
                &mut frames,
                menu,
                sw,
                sh,
                progress,
                status,
            );
        };

        let camera = Camera::new(swapchain_state.extent.aspect_ratio());
        let (render_assets, atlas) = loaded.join().expect("loading thread panicked");
        let render_assets = Arc::new(render_assets);
        let atlas = TextureAtlas::upload(&ctx.device, atlas).map_err(RendererError::Atlas)?;

        splash(&mut menu_pipeline, 0.5, "Creating pipelines...");

        let lightmap = Lightmap::new(&ctx.device);
        let chunk_pipeline =
            ChunkPipeline::new(&ctx.device, swapchain_state.targets(), &atlas, &lightmap);

        let hand_pipeline =
            HandPipeline::new(&ctx.device, swapchain_state.targets(), resources, &lightmap);

        let block_overlay_pipeline =
            BlockOverlayPipeline::new(&ctx.device, swapchain_state.targets(), resources);
        let block_outline_pipeline =
            BlockOutlinePipeline::new(&ctx.device, swapchain_state.targets());

        splash(&mut menu_pipeline, 0.7, "Loading sky and panorama...");

        let sky_pipeline = SkyPipeline::new(&ctx.device, swapchain_state.targets(), resources);

        let weather_pipeline =
            WeatherPipeline::new(&ctx.device, swapchain_state.targets(), resources, &lightmap);
        let world_border_pipeline = pipelines::world_border::WorldBorderPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            resources,
        );
        let custom_geometry_pipeline = pipelines::custom_geometry::CustomGeometryPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            resources,
            &atlas,
            &lightmap,
        );
        let map_pipeline = pipelines::map::MapPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            resources,
            &lightmap,
        );

        let particle_pipeline =
            ParticlePipeline::new(&ctx.device, swapchain_state.targets(), &atlas, &lightmap);

        let cloud_pipeline = CloudPipeline::new(&ctx.device, swapchain_state.targets(), resources);

        let panorama_pipeline = PanoramaPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            pipelines::panorama::resolve_panorama_faces(resources),
        );

        splash(&mut menu_pipeline, 0.9, "Finalizing...");

        // Wide arms until the profile's skin (and its model flag) is fetched.
        let skin_preview = SkinPreviewPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            hand_pipeline.skin_texture(),
            hand_pipeline.skin_sampler(),
            false,
        );

        let book_preview =
            BookPreviewPipeline::new(&ctx.device, swapchain_state.targets(), resources);

        let entity_outline =
            EntityOutline::new(&ctx.device, swapchain_state.targets(), swapchain_extent);
        let world_scaler = world_scale::WorldScaler::new(&ctx.device, swapchain_state.targets());
        let post_effects =
            PostEffects::new(&ctx.device, swapchain_state.targets(), swapchain_extent);
        menu_pipeline.set_blur_texture(
            &ctx.device,
            post_effects.blurred_texture(),
            post_effects.blurred_sampler(),
        );

        let entity_renderer =
            EntityRenderer::new(&ctx.device, swapchain_state.targets(), resources, &lightmap);

        let moving_block_buffers = MovingBlockBuffers::new(&ctx.device);

        let entity_shadow_pipeline =
            EntityShadowPipeline::new(&ctx.device, swapchain_state.targets(), resources);

        let block_entity_pipeline =
            BlockEntityPipeline::new(&ctx.device, swapchain_state.targets(), resources, &lightmap);

        let chunk_border_pipeline = pipelines::chunk_borders::ChunkBorderPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
        );

        // Eternal: F3+B entity hitboxes.
        let hitbox_pipeline = pipelines::chunk_borders::ChunkBorderPipeline::with_capacity(
            &ctx.device,
            swapchain_state.targets(),
            crate::entity::hitbox_debug::MAX_LINES * 2,
        );

        let chunk_buffers = ChunkBufferStore::new(&ctx.device, ctx.indirect_draw);

        let mut item_entity_pipeline = pipelines::item_entity::ItemEntityPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            &atlas,
            &lightmap,
        );

        let held_item_pipeline = pipelines::held_item::HeldItemPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            &atlas,
            &model_inputs,
            &lightmap,
        );

        splash(&mut menu_pipeline, 0.95, "Caching item meshes...");
        // After the last splash, which may grow the glyph atlases it binds.
        let world_text_pipeline = WorldTextPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            menu_pipeline.mc_font_texture(),
            menu_pipeline.mc_font_color_texture(),
            menu_pipeline.mc_font_sampler(),
            &lightmap,
        );

        let initial_slot_px =
            pipelines::gui_item_atlas::slot_px_for_screen(sw, sh, font_options.uniform);
        let gui_item_atlas = build_gui_item_atlas(&ctx.device, &mut menu_pipeline, initial_slot_px);

        let gui_item_pipeline = pipelines::gui_item::GuiItemPipeline::new(
            &ctx.device,
            gui_item_atlas.targets(),
            gui_item_atlas.atlas_px(),
            &atlas,
            &lightmap,
        );

        warm_item_meshes(
            &ctx.device,
            &mut item_entity_pipeline,
            &atlas.uv_map,
            &render_assets,
        );
        // Eternal: room for a stamp per pack pass with ETERNAL_PACK_STAMPS.
        let stamps = if pipelines::shaderpack::detail_stamps() {
            64
        } else {
            24
        };
        let gpu_timer = rhi::backend::GpuTimer::new(&ctx, stamps);

        Ok(Self {
            ctx,
            swapchain: swapchain_state,
            camera,
            render_assets,
            atlas,
            chunk_pipeline,
            lightmap,
            hand_pipeline,
            skin_parts: 0,
            inverse_arm_heights: [0.0; 2],
            block_overlay_pipeline,
            block_outline_pipeline,
            core_lines_hide_camera_block: false,
            sky_pipeline,
            panorama_pipeline,
            menu_pipeline,
            menu_blur_radius: crate::renderer::gui::DEFAULT_MENU_BACKGROUND_BLURRINESS,
            entity_outline,
            world_scaler,
            render_scale: 100,
            upscale_sharpening: false,
            post_effects,
            skin_preview,
            book_preview,
            entity_renderer,
            entity_shadow_pipeline,
            moving_block_buffers,
            block_entity_pipeline,
            shader_pack: None,
            pack_block_states: None,
            pack_compile: None,
            shader_pack_selected: None,
            pack_error: None, // Eternal
            pack_world: Default::default(),
            chunk_border_pipeline,
            hitbox_pipeline,
            item_entity_pipeline,
            held_item_pipeline,
            weather_pipeline,
            world_border_pipeline,
            custom_geometry_pipeline,
            map_pipeline,
            map_quads: Vec::new(),
            map_quads_spare: Vec::new(),
            held_map_arms: Vec::new(),
            custom_quads: (Vec::new(), 0.0),
            text_displays: Vec::new(),
            particle_pipeline,
            cloud_pipeline,
            world_text_pipeline,
            pack_drew_cracks: false,
            pack_drew_outline: false,
            pack_drew_clouds: false,
            world_text_scratch: WorldTextVertices::default(),
            held_memo: Default::default(),
            dynamic_lights: Default::default(),
            sign_layouts: Default::default(),
            gui_item_pipeline,
            gui_item_atlas,
            gui_item_scratch: Default::default(),
            font_options,
            chunk_buffers,
            distant: None,
            distant_columns: HashMap::new(),
            chunk_visibility: Arc::default(),
            frames,
            gpu_timer,
            screenshot: screenshot::ScreenshotCapture::new(game_dir.to_path_buf()),
            swapchain_dirty: false,
            suspended: false,
            vsync,
            width: swapchain_extent.width,
            height: swapchain_extent.height,
            last_timings: RenderTimings::default(),
            default_skin: crate::player::default_skin::STEVE,
            pending_skin: None,
            retired: util::Retired::default(),
            glint_texture: None,
            local_fishing_hand: None,
        })
        .map(|mut renderer| {
            renderer.reload_glint(resources);
            renderer
        })
    }

    /// Eternal: the local player's hand holding the rod they fish with.
    pub fn set_local_fishing_hand(&mut self, hand: Option<usize>) {
        self.local_fishing_hand = hand;
    }

    /// Eternal: loads the glint texture from the resource packs and binds
    /// it for the item pipelines; without one, nothing glints.
    fn reload_glint(&mut self, resources: &dyn ResourceManager) {
        let device = &self.ctx.device;
        let id = crate::assets::AssetId::parse("minecraft:misc/enchanted_glint_item")
            .resource_id("textures", ".png")
            .ok();
        let pixels = id.and_then(|id| util::load_asset_png(resources, &id));
        let texture = pixels.map(|(pixels, width, height)| {
            util::create_sampled_texture(device, "enchanted_glint", &pixels, width, height)
        });
        let handle = texture.as_ref().map(rhi::backend::Texture::handle);
        self.item_entity_pipeline.set_glint_texture(device, handle);
        self.held_item_pipeline.set_glint_texture(device, handle);
        self.gui_item_pipeline.set_glint_texture(device, handle);
        if let Some(old) = std::mem::replace(&mut self.glint_texture, texture) {
            old.destroy(device);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_splash(
        ctx: &rhi::backend::Context,
        swapchain: &rhi::backend::Swapchain,
        frames: &mut rhi::backend::Frames,
        menu: &mut MenuOverlayPipeline,
        sw: f32,
        sh: f32,
        progress: f32,
        status: &str,
    ) -> Result<(), RendererError> {
        let elements = splash_elements(sw, sh, progress, status);
        let mesh = menu.prepare_mesh(&elements, &HashMap::new());

        frames.wait(&ctx.device)?;
        let Ok(rhi::Acquired::Image {
            index: image_index, ..
        }) = frames.acquire(&ctx.device, swapchain)
        else {
            return Ok(());
        };
        let encoder = frames.begin(&ctx.device)?;
        let frame = frames.index();
        // Eternal: anything a growth retires goes once the splash frame is
        // idle.
        let mut retired = util::Retired::default();
        menu.flush_glyph_uploads(&ctx.device, &encoder, frame, &mut retired);

        let mut pass = encoder.begin_render_pass(
            &ctx.device,
            &swapchain.pass(image_index, rhi::LoadOp::Clear([0.0, 0.0, 0.0, 1.0])),
        );
        menu.draw_prepared(&ctx.device, &mut pass, frame, sw, sh, mesh, 0);
        pass.end();
        swapchain.ready_to_present(&encoder, image_index);
        frames.submit_and_present(encoder, ctx, swapchain, image_index)?;
        ctx.device.wait_idle();
        retired.destroy_all(&ctx.device);

        Ok(())
    }

    pub fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 {
            return;
        }
        self.width = new_size.width;
        self.height = new_size.height;
        self.swapchain_dirty = true;
        self.camera
            .set_aspect_ratio(new_size.width as f32 / new_size.height as f32);
    }

    /// Stops rendering while the app is in the background, dropping the
    /// surface and swapchain unless they outlive it, but keeping the device
    /// and every other resource.
    pub fn suspend(&mut self) {
        self.ctx.device.wait_idle();
        // Eternal: an offscreen frame's targets go with the surface.
        self.swapchain.end_offscreen(&self.ctx.device);
        if !KEEPS_SURFACE_WHEN_SUSPENDED {
            self.swapchain.release_surface(&self.ctx);
            self.ctx.destroy_surface();
        }
        self.suspended = true;
    }

    /// Picks up rendering again, rebuilding the surface and swapchain if
    /// `suspend` dropped them.
    pub fn resume(&mut self, window: &Window) -> Result<(), RendererError> {
        if !self.suspended {
            return Ok(());
        }
        if KEEPS_SURFACE_WHEN_SUSPENDED {
            self.suspended = false;
            return Ok(());
        }
        self.ctx.recreate_surface(window)?;
        self.suspended = false;
        self.recreate_swapchain()
    }

    /// Eternal: Render Scale (percent) and Upscale Sharpening, from the
    /// settings.
    pub fn set_render_scale(&mut self, percent: u32, sharpen: bool) {
        self.upscale_sharpening = sharpen;
        if self.render_scale == percent {
            return;
        }
        self.render_scale = percent;
        if percent == 100 {
            // Its image and depth are no longer drawn into.
            self.swapchain.drop_scaled(&self.ctx.device);
            if let Some(distant) = &mut self.distant {
                distant.pipeline.drop_targets(&self.ctx.device);
            }
        }
    }

    /// Eternal: sends the world's drawing into Render Scale's image when it
    /// is not at 100%; whether it did.
    fn begin_scaled_world(&mut self, encoder: &rhi::backend::CommandEncoder) -> bool {
        if self.render_scale == 100 || self.swapchain.is_offscreen() {
            return false;
        }
        let target = world_scale::scaled_extent(self.swapchain.extent, self.render_scale);
        match self.swapchain.ensure_scaled(&self.ctx.device, target) {
            Ok(made) => {
                if made {
                    if let Some(world) = self.swapchain.scaled_texture() {
                        self.world_scaler.bind(&self.ctx.device, world);
                    }
                    // Its targets read the depth that was swapped.
                    if let Some(distant) = &mut self.distant {
                        distant.pipeline.drop_targets(&self.ctx.device);
                    }
                }
            }
            Err(error) => {
                tracing::error!("Render Scale image failed: {error}");
                self.render_scale = 100;
                return false;
            }
        }
        self.swapchain.scaled_to_attachment(encoder);
        self.swapchain.enter_scaled()
    }

    pub fn set_vsync(&mut self, vsync: crate::renderer::vsync_mode::VsyncMode) {
        if self.vsync != vsync {
            self.vsync = vsync;
            self.swapchain_dirty = true;
        }
    }

    /// Under FIFO, blocks until at most one frame is queued for display so the
    /// next frame's input isn't sampled ahead of a full queue.
    pub fn pace_frame(&mut self) {
        // Bounded so a minimized/occluded window can't stall the loop.
        const PACE_TIMEOUT_NS: u64 = 100_000_000;

        self.last_timings.pace_ms = 0.0;
        // Eternal: Reflex or Anti-Lag, in every present mode.
        if !self.suspended && !self.swapchain_dirty && !self.swapchain.is_offscreen() {
            self.frames
                .low_latency_input(&self.ctx.device, &self.swapchain);
        }
        if self.suspended || self.swapchain_dirty || !self.swapchain.is_fifo() {
            return;
        }
        let t_pace = std::time::Instant::now();
        self.swapchain_dirty |= !self
            .frames
            .pace(&self.ctx, &self.swapchain, PACE_TIMEOUT_NS);
        self.last_timings.pace_ms = t_pace.elapsed().as_secs_f32() * 1000.0;
    }

    /// Reopens the frame's pass after an offscreen detour, keeping what it
    /// drew.
    pub fn set_menu_blur_radius(&mut self, radius: u8) {
        self.menu_blur_radius = radius;
    }

    /// Eternal: the GUI scale and world time a resource pack's core shaders
    /// read, set each frame before drawing (`game_time` in ticks; 0 with no
    /// world).
    pub fn set_core_gui(&mut self, gui_scale: f32, game_time: i64) {
        let camera = self.camera_render_position();
        let block = camera.floor();
        self.menu_pipeline
            .set_core_gui(pipelines::menu_overlay::CoreGuiFrame {
                gui_scale,
                // Vanilla `GameTime`: the tick within the day, as a fraction.
                game_time: game_time.rem_euclid(24000) as f32 / 24000.0,
                menu_blur_radius: i32::from(self.menu_blur_radius),
                camera_block: [block.x as i32, block.y as i32, block.z as i32],
                camera_offset: (block - camera).as_vec3().to_array(),
            });
    }

    /// Eternal: whether the cull's counts are read back (F3, harness report).
    pub fn set_cull_stats(&mut self, wanted: bool) {
        self.chunk_buffers.set_cull_stats(wanted);
    }

    pub fn set_chunk_fade_ms(&mut self, fade_ms: u32) {
        self.chunk_buffers.set_fade_ms(fade_ms);
    }

    /// Vanilla `GuiRenderer.draw`: draws the elements before the first blur
    /// marker, then blurs the frame there (`processBlurEffect`). The blur is
    /// written back over the frame for `BlurBackground`, and only kept as the
    /// frosted panels' texture for `BlurBackdrop`. Returns the reopened pass
    /// and the next vertex base.
    fn draw_until_blur(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        image_index: u32,
        frame: usize,
        mut pass: rhi::backend::RenderPassEncoder,
        pre_blur: Option<(MenuMesh, bool)>,
    ) -> (rhi::backend::RenderPassEncoder, u32) {
        let Some((mesh, in_place)) = pre_blur else {
            return (pass, 0);
        };
        let extent = self.swapchain.extent;
        let vbase = self.menu_pipeline.draw_prepared(
            &self.ctx.device,
            &mut pass,
            frame,
            extent.width as f32,
            extent.height as f32,
            mesh,
            0,
        );
        // Vanilla `extractBlurredBackground` skips a radius under 1.
        if !in_place || self.menu_blur_radius > 0 {
            pass.end();
            self.post_effects.blur(
                &self.ctx.device,
                encoder,
                self.swapchain.image(image_index),
                self.menu_blur_radius,
            );
            pass = self.resume_frame_pass(encoder, image_index);
            if in_place {
                self.post_effects.finish(&mut pass);
            }
        }
        (pass, vbase)
    }

    fn resume_frame_pass(
        &self,
        encoder: &rhi::backend::CommandEncoder,
        image_index: u32,
    ) -> rhi::backend::RenderPassEncoder {
        encoder.begin_render_pass(
            &self.ctx.device,
            &self.swapchain.pass(image_index, rhi::LoadOp::Load),
        )
    }

    /// Selects the shader pack at `path`, or turns packs off with `None`. The
    /// pack's programs compile on the next world frame.
    pub fn set_shader_pack(&mut self, path: Option<&std::path::Path>) -> Result<(), String> {
        if self.shader_pack_selected.as_deref() == path {
            return Ok(());
        }
        self.shader_pack_selected = path.map(std::path::Path::to_path_buf);
        self.pack_compile = None;
        if let Some((_, Some(mut pack))) = self.shader_pack.take() {
            // Eternal: retired, not waited out.
            self.retired.defer(move |device| pack.destroy(device));
        }
        let Some(path) = path else {
            return Ok(());
        };
        let pack = Arc::new(crate::shaderpack::ShaderPack::open(path).map_err(|e| e.to_string())?);
        // Eternal: the overworld's programs compile now, on a worker, so they
        // are ready by the first world frame.
        self.pack_compile = Some(async_reload::PackCompile::spawn(
            Arc::clone(&pack),
            "minecraft:overworld",
        ));
        self.shader_pack = Some((pack, None));
        Ok(())
    }

    /// Eternal: forgets the selected pack so the next `set_shader_pack` opens
    /// it again, with the settings just saved.
    pub fn reload_shader_pack(&mut self) {
        tracing::info!("Shader pack reloading after a settings change");
        self.shader_pack_selected = None;
    }

    /// Sets what the shader pack reads about the player's surroundings.
    pub fn set_pack_world(&mut self, world: pipelines::shaderpack::PackWorld) {
        self.pack_world = world;
    }

    /// Draws a world frame's geometry and full-screen passes through the
    /// selected shader pack, before the swapchain pass draws its `final`;
    /// `false` when no pack draws this frame.
    fn render_pack_world(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        mode: &RenderMode,
    ) -> bool {
        use pipelines::entity_renderer::PackLayer;
        use pipelines::shaderpack::{PackFrame, PackGeometry, PackRenderer};

        use crate::shaderpack::programs::Stage;
        let RenderMode::World {
            sky,
            moving_blocks,
            entities,
            block_entities,
            render_distance,
            hand_light,
            eyes_in_water,
            weather,
            item_entities,
            destroy_info,
            block_render,
            block_outline,
            cloud_mode,
            distant_terrain,
            ..
        } = mode
        else {
            return false;
        };
        if self.camera.top_down().is_some() {
            return false;
        }
        let outline = shown_outline(
            &self.camera,
            self.core_lines_hide_camera_block,
            *block_outline,
        );
        let screen = [
            self.swapchain.extent.width as f32,
            self.swapchain.extent.height as f32,
        ];
        let dimension = match sky.skybox {
            crate::world::environment::Skybox::Overworld => "minecraft:overworld",
            crate::world::environment::Skybox::End => "minecraft:the_end",
            crate::world::environment::Skybox::None => "minecraft:the_nether",
        };
        let Some((files, built)) = &mut self.shader_pack else {
            return false;
        };
        if built.as_ref().is_some_and(|p| p.dimension() != dimension)
            && let Some(mut pack) = built.take()
        {
            // Eternal: retired, not waited out.
            self.retired.defer(move |device| pack.destroy(device));
        }
        if built.is_none() {
            // Eternal: the programs compile on a worker; the world draws
            // without the pack until they are done.
            let job = match self.pack_compile.take() {
                Some(job) if job.dimension == dimension => job,
                _ => async_reload::PackCompile::spawn(Arc::clone(files), dimension),
            };
            if !job.is_finished() {
                self.pack_compile = Some(job);
                return false;
            }
            let programs = match job.join() {
                Ok(programs) => programs,
                Err(e) => {
                    tracing::error!("Shader pack {} failed: {e}", files.name);
                    self.pack_error = Some(e.to_string()); // Eternal
                    self.shader_pack = None;
                    return false;
                }
            };
            match PackRenderer::with_programs(
                &self.ctx.device,
                files,
                programs,
                dimension,
                self.swapchain.extent,
                self.swapchain.targets(),
                &self.atlas,
                &self.lightmap,
            ) {
                Ok(mut pack) => {
                    if let Some(states) = &self.pack_block_states {
                        pack.write_block_states(&self.ctx.device, states);
                    }
                    *built = Some(pack);
                }
                Err(e) => {
                    tracing::error!("Shader pack {} failed: {e}", files.name);
                    self.pack_error = Some(e.to_string()); // Eternal
                    self.shader_pack = None;
                    return false;
                }
            }
        }
        let Some(mut pack) = self.shader_pack.as_mut().and_then(|(_, p)| p.take()) else {
            return false;
        };
        // Eternal: Render Scale draws the pack at the world's image's size.
        pack.resize(&self.ctx.device, self.swapchain.extent);
        pack.gpu_timer = self.gpu_timer.take(); // Eternal: per-stage pack stamps

        let device = &self.ctx.device;
        let (view, projection) = self.camera.pack_matrices();
        let (near, _) = self.camera.planes();
        // Eternal: distant terrain through the pack's `dh_terrain`.
        let distant_on = *distant_terrain > 0 && self.distant.is_some() && pack.has_distant();
        let (dh_projection, dh_near) = self
            .camera
            .pack_distant_projection(eternal_terrain::distant::gpu::DISTANT_FAR);
        let pack_distant = distant_on.then_some(pipelines::shaderpack::PackDistant {
            projection: dh_projection,
            near: dh_near,
            far: eternal_terrain::distant::gpu::DISTANT_FAR,
            render_distance: (*distant_terrain * 16) as f32,
        });
        let anchor = self.camera.anchor();
        let eye = self.camera_render_position();
        let attributes = &sky.attributes;
        pack.prepare(
            frame,
            &PackFrame {
                view,
                projection,
                camera: eye,
                eye: self.camera.eye_from_anchor(),
                anchor: anchor.as_ivec3(),
                day_time: sky.day_time,
                sun_angle_degrees: attributes.sun_angle,
                moon_phase: attributes.moon_phase,
                rain: sky.rain(),
                fog_color: sky.fog_color,
                sky_color: attributes.sky_color,
                fog: [attributes.fog_start_distance, attributes.fog_end_distance],
                near,
                // Iris's `far` is vanilla `GameRenderer.getRenderDistance`,
                // the render distance in blocks, not the depth's far plane
                // (four times that, or more here): packs fog the chunks'
                // edge with it, and Complementary's `dh_terrain` discards
                // distant terrain nearer than 0.4 of it.
                far: (*render_distance * 16) as f32,
                eye_light: [
                    f32::from(hand_light.block()) * 16.0,
                    f32::from(hand_light.sky()) * 16.0,
                ],
                eye_in_water: *eyes_in_water,
                screen_brightness: self.lightmap.brightness(),
                atlas_size: self.atlas.size,
                world: self.pack_world.clone(),
                cloud_height: attributes.cloud_height, // Eternal:
                distant: pack_distant,
            },
        );
        pack.clear(encoder, sky.fog_color);
        self.moving_block_buffers
            .upload(device, frame, moving_blocks);
        let terrain_box = pack.shadow_settings().terrain_box();
        let view_planes = self.camera.frustum_planes();
        let view_cull = pack.shadow_view_cull();
        let shadow_planes = pack.shadow_view_projection().map(|shadow| {
            let planes = Camera::planes_from_view_projection(shadow);
            let light =
                chunk::shadow_light::toward_light(shadow).map_or([0.0; 3], |l| l.to_array()); // Eternal:
            self.chunk_buffers.dispatch_shadow_cull(
                device,
                encoder,
                frame,
                &planes,
                anchor,
                eye,
                light,
                terrain_box,
                view_cull.then_some(&view_planes),
            );
            planes
        });

        let chunks = &self.chunk_buffers;
        let moving_blocks = &self.moving_block_buffers;
        let cutout_prepass = !rhi::perf_off("cutout_prepass");
        let terrain = |pack: &mut PackRenderer, geometry, view| {
            if let Some((mut pass, binding)) = pack.begin_geometry(device, encoder, frame, geometry)
            {
                pass.set_bind_group(3, pack.atlas_group);
                for layer in [Layer::Solid, Layer::Cutout] {
                    // Eternal: solid terrain through the early-depth copy
                    // (`shaderpack::early_z`), cutout through the pack's own.
                    if let Some(early) = binding.variant {
                        pass.set_pipeline(if layer == Layer::Solid {
                            &early
                        } else {
                            &binding.pipeline
                        });
                    }
                    // Eternal: Iris's terrain alpha reference per layer.
                    let reference: f32 = if layer == Layer::Cutout { 0.5 } else { 0.0 };
                    pass.set_push_constants(
                        rhi::ShaderStages::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&reference),
                    );
                    // Eternal: cutout's depth first, then shading over it
                    // (`Program::cutout`).
                    if layer == Layer::Cutout
                        && let Some((pre, _)) = binding.cutout.filter(|_| cutout_prepass)
                    {
                        pass.set_pipeline(&pre);
                        chunks.draw_indirect_with(&pass, frame, layer, view, &mut |id, v| {
                            pack.bind_arena(device, &pass, id, v)
                        });
                        moving_blocks.draw(&pass, frame, layer, &mut |id, v| {
                            pack.bind_arena(device, &pass, id, v)
                        });
                    }
                    if layer == Layer::Cutout
                        && let Some((_, main)) = binding.cutout.filter(|_| cutout_prepass)
                    {
                        pass.set_pipeline(&main);
                    }
                    // Eternal: each arena's vertices bound for `at_midBlock`.
                    chunks.draw_indirect_with(&pass, frame, layer, view, &mut |id, v| {
                        pack.bind_arena(device, &pass, id, v)
                    });
                    moving_blocks.draw(&pass, frame, layer, &mut |id, v| {
                        pack.bind_arena(device, &pass, id, v)
                    });
                }
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        };
        let water = |pack: &mut PackRenderer, geometry, view| {
            if let Some((pass, _)) = pack.begin_geometry(device, encoder, frame, geometry) {
                pass.set_bind_group(3, pack.atlas_group);
                chunks.draw_indirect_with(&pass, frame, Layer::Translucent, view, &mut |id, v| {
                    pack.bind_arena(device, &pass, id, v)
                });
                moving_blocks.draw(&pass, frame, Layer::Translucent, &mut |id, v| {
                    pack.bind_arena(device, &pass, id, v)
                });
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        };
        let cull_distance = entity_cull_distance(*render_distance);
        // Eternal: the shadow pass's own limit (`entityShadowDistanceMul`).
        let shadow_entity_distance = cull_distance.min(pack.shadow_settings().entity_distance());
        let entity_renderer = &mut self.entity_renderer;
        let mut draw_entities =
            |pack: &mut PackRenderer, geometry, frustum: &[[f32; 4]; 6], shadow: DrawTarget| {
                if let Some((mut pass, binding)) =
                    pack.begin_geometry(device, encoder, frame, geometry)
                {
                    entity_renderer.pack_binding = Some(binding);
                    entity_renderer.draw(
                        &mut pass,
                        frame,
                        entities,
                        frustum,
                        anchor,
                        eye,
                        if matches!(shadow, DrawTarget::Shadow(_)) {
                            shadow_entity_distance
                        } else {
                            cull_distance
                        },
                        shadow,
                    );
                    entity_renderer.pack_binding = None;
                    pack.end_geometry(encoder, pass, geometry, frame);
                }
            };
        let particles = &self.particle_pipeline;
        // Iris draws opaque particles before deferred and translucent ones
        // after water, where vanilla submits each layer.
        let draw_particles = |pack: &mut PackRenderer, translucent: bool| {
            let geometry = if translucent {
                PackGeometry::ParticlesTranslucent
            } else {
                PackGeometry::Particles
            };
            if particles.has_layer(translucent)
                && let Some((pass, _)) = pack.begin_geometry(device, encoder, frame, geometry)
            {
                particles.draw_pack(&pass, frame, translucent);
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        };
        let block_entity_pipeline = &mut self.block_entity_pipeline;
        let mut draw_block_entities = |pack: &mut PackRenderer, geometry| {
            if let Some((mut pass, binding)) = pack.begin_geometry(device, encoder, frame, geometry)
            {
                block_entity_pipeline.pack_binding = Some(binding);
                let items = if geometry == PackGeometry::ShadowBlockEntities {
                    block_entities.items
                } else {
                    block_entities.camera()
                };
                block_entity_pipeline.draw(device, &mut pass, frame, anchor, items);
                block_entity_pipeline.pack_binding = None;
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        };

        // Iris's shadow pass: terrain, entities and block entities from the
        // sun or moon, `shadowtex1` copied before its translucents.
        // TODO: `shadowDistanceRenderMul` and `entityShadowDistanceMul`.
        // Eternal: the pack's `setup` and `begin` compute programs.
        pack.begin_compute(device, encoder, frame);
        if let Some(planes) = shadow_planes {
            terrain(&mut pack, PackGeometry::ShadowTerrain, View::Shadow);
            let casters = DrawTarget::Shadow(pack.shadow_casters);
            draw_entities(&mut pack, PackGeometry::ShadowEntities, &planes, casters);
            draw_block_entities(&mut pack, PackGeometry::ShadowBlockEntities);
            pack.copy_opaque_depth(encoder, true);
            water(&mut pack, PackGeometry::ShadowWater, View::Shadow);
        }
        pack.run_full_screen(device, encoder, frame, Stage::Prepare);
        // Drawn underwater too, as Iris does; the pack fogs it.
        // TODO: skipped in lava and powder snow, or under an effect that
        // blocks the sky (`LevelRenderer.addSkyPass`).
        let draws: Vec<_> = self
            .sky_pipeline
            .horizon(sky, *render_distance)
            .filter(|_| pack.horizon)
            .into_iter()
            .chain(
                self.sky_pipeline
                    .draws(&self.camera, sky, pack.sun_path_rotation()),
            )
            .collect();
        let sky_first = rhi::perf_off("sky_late");
        if sky_first {
            pack.draw_sky(device, encoder, frame, &self.sky_pipeline, &draws);
        }

        let frustum = self.camera.frustum_planes();
        terrain(&mut pack, PackGeometry::Terrain, View::Camera);
        // Eternal: the sky after opaque terrain, on the far plane: the depth
        // test skips every pixel terrain covers.
        if !sky_first {
            pack.draw_sky(device, encoder, frame, &self.sky_pipeline, &draws);
        }
        // Eternal: distant terrain culled against the pack's depth, then its
        // opaque sections through `dh_terrain` into the pack's targets and
        // its own depth, where the chunks drew nothing.
        let distant_eye = eye;
        let distant_drew = match self.distant.as_mut().filter(|_| distant_on) {
            Some(distant) => {
                distant.buffers.update_roots(distant_eye);
                let drew = distant.buffers.top_count() > 0;
                if drew {
                    distant.pipeline.render(
                        device,
                        encoder,
                        frame,
                        &mut distant.buffers,
                        &self.camera,
                        distant_eye,
                        *render_distance,
                        pack.frame_depth(),
                        self.swapchain.extent,
                        sky.cardinal_light.table(),
                        None,
                    );
                    let draw = pack_distant_draw(&distant.buffers, distant_eye);
                    if let Some(pass) = pack.begin_distant(
                        device,
                        encoder,
                        frame,
                        PackGeometry::Distant,
                        &draw,
                        dh_projection,
                    ) {
                        use eternal_terrain::distant::gpu::Region;
                        // This frame's list, built by the render above.
                        distant.buffers.draw_listed(&pass, Region::Opaque);
                        pack.end_geometry(encoder, pass, PackGeometry::Distant, frame);
                    }
                }
                drew
            }
            None => false,
        };
        draw_entities(
            &mut pack,
            PackGeometry::Entities,
            &frustum,
            DrawTarget::Camera,
        );
        draw_block_entities(&mut pack, PackGeometry::BlockEntities);
        // Eternal: dropped and thrown items through `gbuffers_entities`,
        // the block-break cracks through `gbuffers_damagedblock`, as Iris
        // draws them; what they leave out still draws late.
        if !item_entities.is_empty()
            && let Some((mut pass, binding)) =
                pack.begin_geometry(device, encoder, frame, PackGeometry::Items)
        {
            pass.set_bind_group(3, pack.atlas_group);
            self.item_entity_pipeline
                .draw_pack(&mut pass, binding.pipeline, item_entities);
            pack.end_geometry(encoder, pass, PackGeometry::Items, frame);
        }
        self.pack_drew_cracks = false;
        if !destroy_info.is_empty()
            && let Some((mut pass, binding)) =
                pack.begin_geometry(device, encoder, frame, PackGeometry::DamagedBlock)
        {
            self.block_overlay_pipeline.draw_pack(
                &mut pass,
                frame,
                binding.pipeline,
                *block_render,
                destroy_info,
                anchor,
            );
            self.pack_drew_cracks = true;
            pack.end_geometry(encoder, pass, PackGeometry::DamagedBlock, frame);
        }
        // TODO: `separateEntityDraws`, which draws these after translucent
        // terrain instead.
        for layer in PackLayer::ALL {
            if !entity_renderer.has_pack_layer(layer) {
                continue;
            }
            let geometry = layer.geometry();
            if let Some((mut pass, binding)) = pack.begin_geometry(device, encoder, frame, geometry)
            {
                entity_renderer.pack_binding = Some(binding);
                // Eternal: entity textures' own LabPBR maps.
                entity_renderer.pack_pbr_sets = entity_renderer
                    .pbr_textures()
                    .into_iter()
                    .filter_map(|maps| {
                        Some((maps[0], pack.pbr_sampler_set(device, geometry, maps)?))
                    })
                    .collect();
                entity_renderer.draw_pack_layer(&mut pass, frame, layer);
                entity_renderer.pack_binding = None;
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        }
        draw_particles(&mut pack, false);
        pack.copy_opaque_depth(encoder, false);
        pack.run_full_screen(device, encoder, frame, Stage::Deferred);
        // Eternal: distant water through `dh_water`, farther than any chunk's.
        if distant_drew && let Some(distant) = &self.distant {
            let draw = pack_distant_draw(&distant.buffers, distant_eye);
            if let Some(pass) = pack.begin_distant(
                device,
                encoder,
                frame,
                PackGeometry::DistantWater,
                &draw,
                dh_projection,
            ) {
                distant
                    .buffers
                    .draw_bound(&pass, eternal_terrain::distant::gpu::Region::Translucent);
                pack.end_geometry(encoder, pass, PackGeometry::DistantWater, frame);
            }
        }
        water(&mut pack, PackGeometry::Water, View::Camera);
        draw_particles(&mut pack, true);
        // Eternal: rain and snow through `gbuffers_weather`, after the
        // translucents, as Iris draws them.
        if let Some((pass, _)) = pack.begin_geometry(device, encoder, frame, PackGeometry::Weather)
        {
            self.weather_pipeline
                .draw_pack(&pass, frame, &self.camera, sky, weather);
            pack.end_geometry(encoder, pass, PackGeometry::Weather, frame);
        }
        // Eternal: vanilla's clouds through `gbuffers_clouds`, as Iris draws
        // them, into the pack's buffers rather than over its final image.
        self.pack_drew_clouds = false;
        if pack.vanilla_clouds()
            && !*eyes_in_water
            && let Some((mut pass, binding)) =
                pack.begin_geometry(device, encoder, frame, PackGeometry::Clouds)
        {
            pass.set_bind_group(3, pack.white_group);
            self.pack_drew_clouds = self.cloud_pipeline.draw_pack(
                &mut pass,
                frame,
                binding.pipeline,
                &self.camera,
                sky,
                *cloud_mode,
            );
            pack.end_geometry(encoder, pass, PackGeometry::Clouds, frame);
        }
        // Eternal: the block outline through `gbuffers_line`, as Iris draws
        // it, so it takes the pack's fog and lighting.
        self.pack_drew_outline = false;
        if let Some((origin, boxes)) = outline
            && let Some((mut pass, binding)) =
                pack.begin_geometry(device, encoder, frame, PackGeometry::Lines)
        {
            pass.set_bind_group(3, pack.white_group);
            self.block_outline_pipeline.draw_pack(
                &mut pass,
                frame,
                binding.pipeline,
                boxes,
                origin,
                screen,
            );
            self.pack_drew_outline = true;
            pack.end_geometry(encoder, pass, PackGeometry::Lines, frame);
        }
        pack.run_full_screen(device, encoder, frame, Stage::Composite);
        // TODO: weather, clouds, dropped items, thrown items, item frames,
        // paintings, XP orbs, a burning entity's flames, the block-break
        // overlay and entity shadows through their `gbuffers_*` programs; the
        // block outline and chunk borders over the pack's depth; name tags
        // and sign text through `gbuffers_entities_translucent` (Iris's `TEXT`
        // and `TEXT_BG`), which needs the glyph atlas as an RGBA 2D texture.
        self.gpu_timer = pack.gpu_timer.take(); // Eternal
        if let Some((_, slot)) = &mut self.shader_pack {
            *slot = Some(pack);
        }
        true
    }

    fn recreate_swapchain(&mut self) -> Result<(), RendererError> {
        self.ctx.device.wait_idle();

        let old_targets = self.swapchain.targets();
        self.swapchain.rebuild(
            &self.ctx,
            &mut self.frames,
            self.width,
            self.height,
            self.vsync,
        )?;
        // Its targets read the old swapchain's depth.
        if let Some(distant) = &mut self.distant {
            distant.pipeline.drop_targets(&self.ctx.device);
        }

        // Adopt the swapchain's actual extent (may differ from the requested
        // window size, e.g. macOS fullscreen) so the viewport, menu layout,
        // blur, and camera aspect all agree — otherwise the image
        // stretches/letterboxes.
        self.width = self.swapchain.extent.width;
        self.height = self.swapchain.extent.height;
        self.camera
            .set_aspect_ratio(self.width as f32 / self.height as f32);

        // Pipelines name only their targets' formats, which a resize keeps.
        let targets = self.swapchain.targets();
        if targets != old_targets {
            self.chunk_pipeline.destroy(&self.ctx.device);
            self.chunk_pipeline =
                ChunkPipeline::new(&self.ctx.device, targets, &self.atlas, &self.lightmap);
            if let Some(distant) = &mut self.distant {
                distant.pipeline.rebuild(&self.ctx.device, targets);
            }

            self.hand_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.block_overlay_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.block_outline_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.sky_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.panorama_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.menu_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.skin_preview
                .recreate_pipeline(&self.ctx.device, targets);
            self.book_preview
                .recreate_pipeline(&self.ctx.device, targets);
            self.entity_renderer
                .recreate_pipeline(&self.ctx.device, targets);
            self.entity_outline
                .recreate_pipeline(&self.ctx.device, targets);
            self.world_scaler
                .recreate_pipeline(&self.ctx.device, targets);
            self.post_effects
                .recreate_pipeline(&self.ctx.device, targets);
            self.entity_shadow_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.block_entity_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.item_entity_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.held_item_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.weather_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.world_border_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.custom_geometry_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.map_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.particle_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.world_text_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.cloud_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.chunk_border_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.hitbox_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
        }
        self.entity_outline
            .resize(&self.ctx.device, self.swapchain.extent);
        self.post_effects
            .resize(&self.ctx.device, self.swapchain.extent);
        if let Some((_, slot)) = &mut self.shader_pack
            && let Some(pack) = slot
        {
            if targets == old_targets {
                pack.resize(&self.ctx.device, self.swapchain.extent);
            } else {
                // The final pass draws into the swapchain's format.
                pack.destroy(&self.ctx.device);
                *slot = None;
            }
        }
        self.menu_pipeline.set_blur_texture(
            &self.ctx.device,
            self.post_effects.blurred_texture(),
            self.post_effects.blurred_sampler(),
        );

        self.swapchain_dirty = false;
        Ok(())
    }

    pub fn screen_width(&self) -> u32 {
        self.width
    }

    pub fn screen_height(&self) -> u32 {
        self.height
    }

    #[inline]
    pub const fn last_timings(&self) -> &RenderTimings {
        &self.last_timings
    }

    fn gpu_stamp(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        what: &'static str,
    ) {
        if let Some(timer) = &mut self.gpu_timer {
            timer.stamp(encoder, frame, what);
        }
    }

    pub fn update_camera(
        &mut self,
        input: &mut dyn camera::LookInput,
        dt: f32,
        sensitivity: f32,
        invert_x: bool,
        invert_y: bool,
    ) {
        self.camera
            .update_look(input, dt, sensitivity, invert_x, invert_y);
    }

    /// Eternal: the plugins' view changes (zoom), from `PluginHost::view`.
    pub fn set_plugin_view(&mut self, view: eternal_plugin_api::ViewTweaks) {
        self.camera.plugin_view = camera::PluginView {
            fov_scale: view.fov_scale,
            hand_fov_scale: view.hand_fov_scale,
            look_scale: view.look_scale,
            smooth_camera: view.smooth_camera,
            bob_scale: view.bob_scale,
        };
    }

    pub fn sync_camera_pos(&mut self, position: Position) {
        self.camera.sync_pos(position);
    }

    pub fn set_sleeping_camera_look(&mut self, yaw_deg: Option<f32>) {
        self.camera.set_sleeping_look(yaw_deg);
    }

    pub fn tick_texture_animations(&mut self) {
        self.atlas.tick_animations();
        // Eternal: custom animations.
        custom_anim::tick();
    }

    pub fn hold_texture_animations(&mut self) {
        self.atlas.hold_animations();
    }

    /// Redraws the lightmap with `info` on the next frame, as vanilla does
    /// once per tick.
    pub fn tick_lightmap(&mut self, info: LightmapInfo) {
        self.lightmap.tick(info);
    }

    pub fn set_entity_camera_look(&mut self, look_dir: Option<LookDirection>) {
        self.camera.set_entity_look(look_dir);
    }

    /// The spectator view effect the world frame runs, if any.
    pub fn set_post_effect(&mut self, effect: Option<PostEffect>) {
        self.post_effects.set(effect, &mut self.retired);
    }

    pub fn set_view_bob(&mut self, walk_dist: f32, bob: f32, enabled: bool) {
        self.camera.set_view_bob(walk_dist, bob, enabled);
    }

    pub fn set_hurt(&mut self, hurt_time: u8, hurt_dir: f32, damage_tilt_strength: f32) {
        self.camera
            .set_hurt(hurt_time, hurt_dir, damage_tilt_strength);
    }

    pub fn reset_camera(&mut self, position: Position, look_dir: LookDirection) {
        self.camera.reset(position, look_dir);
    }

    pub fn set_camera_look_dir(&mut self, look_dir: LookDirection) {
        self.camera.set_look_dir(look_dir);
    }

    /// The part of this tick's vehicle turn the view eases into this frame.
    pub fn set_camera_yaw_ease(&mut self, yaw_ease: f32) {
        self.camera.set_yaw_ease(yaw_ease);
    }

    pub fn set_top_down_radius(&mut self, radius_blocks: f32) {
        self.camera.frame_top_down(radius_blocks);
    }

    pub fn clear_top_down(&mut self) {
        self.camera.clear_top_down();
    }

    pub fn update_third_person_distance(
        &mut self,
        block_render: BlockRenderView<'_>,
        eye_pos: Position,
        chunks: &crate::world::chunk::ChunkStore,
        max_distance: f32,
    ) {
        if self.camera.mode == camera::CameraMode::FirstPerson || self.camera.top_down().is_some() {
            return;
        }
        // Vanilla `Camera.getMaxZoom`: 8 rays from the eye's corners 0.1 out,
        // the camera stopping at the nearest hit, however close, against
        // visual shapes: collision shapes, but none for glass, panes, bars
        // and powder snow, which the camera passes through.
        let max = max_distance as f64;
        let fwd = self.camera.render_look_dir().as_vec().as_dvec3();
        let dir = if self.camera.mode == camera::CameraMode::ThirdPersonFront {
            fwd
        } else {
            -fwd
        };
        let eye: glam::DVec3 = eye_pos.into();
        let world = crate::physics::collision::CollisionWorld::new(
            chunks,
            block_render.block_state_table(),
        );
        let ctx = crate::physics::block_shape::CollisionContext::EMPTY;
        let table = block_render.block_state_table();
        // Eternal: each state's answer is looked up once, and each cell read
        // once; a ray no longer than the nearest hit so far can't improve on
        // it.
        let mut passes: std::collections::HashMap<pomme_block::BlockState, bool> =
            std::collections::HashMap::new();
        let mut dist = max;
        for i in 0..8 {
            let corner = |bit: i32| f64::from((i >> bit & 1) * 2 - 1) * 0.1;
            let from = eye + dvec3(corner(0), corner(1), corner(2));
            // The corner sits at most 0.1 * sqrt(3) from the eye.
            let to = from + dir * (dist + 0.2).min(max);
            let hit = crate::physics::collision::traverse_blocks(from, to, |pos| {
                let state = chunks.get_block_state(pos.x, pos.y, pos.z);
                let see_through = *passes
                    .entry(state)
                    .or_insert_with(|| camera_passes_through(table.block_state_data(state).id()));
                if see_through {
                    return None;
                }
                let boxes: Vec<_> = world
                    .block_boxes_of(state, pos, &ctx)
                    .iter()
                    .map(|b| [b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z])
                    .collect();
                crate::player::interaction::clip_shape(from, to, glam::DVec3::ZERO, &boxes)
                    .map(|(hit, _)| hit)
            });
            if let Some(hit) = hit {
                dist = dist.min(hit.distance(eye));
            }
        }
        // Eternal: in by the 0.05 the near plane sits past vanilla's, so it
        // stays out of the wall.
        self.camera.third_person_dist = (dist - 0.05).max(0.0) as f32;
    }

    pub fn update_fov_mod(&mut self, modifier: f32) {
        self.camera.update_fov_modifier(modifier);
    }

    pub fn set_fluid_fov_factor(&mut self, factor: f32) {
        self.camera.set_fluid_fov_factor(factor);
    }

    pub fn set_death_time(&mut self, death_time: f32) {
        self.camera.set_death_time(death_time);
    }

    pub fn set_render_partial_tick(&mut self, partial_tick: f32) {
        self.camera.set_render_partial_tick(partial_tick);
    }

    pub fn set_base_fov(&mut self, degrees: f32) {
        self.camera.base_fov_degrees = degrees;
    }

    pub fn camera_look_dir(&self) -> LookDirection {
        self.camera.look_dir
    }

    /// Rotation-only view-projection for the locator bar's waypoint pitch test.
    pub fn locator_projection(&self) -> glam::Mat4 {
        self.camera.view_rotation_projection()
    }

    /// Effective camera (yaw, pitch) in degrees, mirrored-view adjusted.
    pub fn camera_effective_look_deg(&self) -> (f32, f32) {
        self.camera.effective_look_deg()
    }

    pub fn camera_fov_degrees(&self) -> f32 {
        self.camera.fov_degrees()
    }

    pub fn camera_pivot_position(&self) -> Position {
        self.camera.position
    }

    /// Camera position used for rendering (eye plus any third-person offset).
    pub fn camera_render_position(&self) -> glam::DVec3 {
        *self.camera.position + self.camera.third_person_offset().as_dvec3()
    }

    /// `CameraRenderState.orientation`.
    pub fn camera_orientation(&self) -> glam::Mat3 {
        self.camera.orientation()
    }

    pub fn camera_rotation_deg(&self) -> (f32, f32) {
        self.camera.rotation_deg()
    }

    /// The render anchor (camera block position); world-space data uploaded
    /// to the GPU is rebased against this in f64 first (see `Camera::anchor`).
    pub fn camera_anchor(&self) -> glam::DVec3 {
        self.camera.anchor()
    }

    /// Six normalized frustum planes (camera-relative, same convention as the
    /// GPU cull), for CPU-side visibility classification of
    /// mesh-scheduling.
    pub fn frustum_planes(&self) -> [[f32; 4]; 6] {
        self.camera.frustum_planes()
    }

    /// Frustum planes widened by `extra_radians` of FOV, for the tier-1 margin.
    pub fn frustum_planes_dilated(&self, extra_radians: f32) -> [[f32; 4]; 6] {
        self.camera.frustum_planes_dilated(extra_radians)
    }

    pub fn cycle_camera_mode(&mut self) {
        self.camera.mode = self.camera.mode.cycle();
    }

    /// Eternal: the pack's random entity texture rules, when on and any.
    pub fn entity_texture_rules(&self) -> Option<Arc<optifine_entity::KindRules>> {
        self.entity_renderer.entity_texture_rules().cloned()
    }

    pub fn is_first_person(&self) -> bool {
        self.camera.mode == camera::CameraMode::FirstPerson
    }

    /// Eternal: whether a detached camera was pulled in so close (backed
    /// against a wall) that it would sit inside the player's own head, so
    /// their model is left out rather than drawn from the inside.
    pub fn camera_in_player_head(&self) -> bool {
        !self.is_first_person()
            && self.camera.top_down().is_none()
            && self.camera.third_person_dist < 0.45
    }

    pub fn gpu_name(&self) -> &str {
        &self.ctx.gpu_name
    }

    pub fn api_version(&self) -> &str {
        &self.ctx.api_version
    }

    /// Eternal: the GPU's maker, for the F3 screen, with the GPU profile's
    /// paths (`AMD · SAM · Anti-Lag`).
    pub fn gpu_vendor(&self) -> &str {
        &self.ctx.gpu_vendor_line
    }

    /// Eternal: device memory in use and in all, in bytes, for the F3
    /// screen: the driver's budget where it reports one.
    /// Eternal: with `ETERNAL_GPU_REPORT` set to a file, writes the live GPU
    /// allocations by name there every few seconds (test builds).
    #[cfg(feature = "test-harness")]
    pub fn write_gpu_report_if_asked(&self) -> bool {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let Some(path) = std::env::var_os("ETERNAL_GPU_REPORT") else {
            return false;
        };
        let mut last = LAST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if last.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
            return false;
        }
        *last = Some(Instant::now());
        let (summary, capacity) = self.ctx.device.allocation_summary();
        let mib = |b: u64| b as f64 / (1024.0 * 1024.0);
        let mut out = format!(
            "capacity {:.1} MiB, allocated {:.1} MiB\n",
            mib(capacity),
            mib(summary.iter().map(|s| s.1).sum())
        );
        for (name, bytes, count) in summary.iter().take(40) {
            out.push_str(&format!("{:9.2} MiB  {count:5}  {name}\n", mib(*bytes)));
        }
        std::fs::write(path, out).ok();
        true
    }

    pub fn vram(&self) -> Option<(u64, u64)> {
        let location = rhi::MemoryLocation::Device;
        match self.ctx.device.memory_budget(location) {
            Some(budget) => Some((budget.usage, budget.budget)),
            None => Some((0, self.ctx.device.memory_bytes(location))).filter(|(_, t)| *t > 0),
        }
    }

    pub fn present_mode(&self) -> Option<rhi::PresentMode> {
        self.swapchain.present_mode()
    }

    pub fn loaded_chunk_count(&self) -> u32 {
        self.chunk_buffers.chunk_count()
    }

    /// See [`ChunkBufferStore::slice_overlap`].
    #[cfg(feature = "test-harness")]
    pub fn chunk_slice_overlap(&self) -> Option<String> {
        self.chunk_buffers.slice_overlap()
    }

    /// See [`ChunkBufferStore::evicted`].
    #[cfg(feature = "test-harness")]
    pub fn chunk_arenas_evicted(&self) -> Result<(), String> {
        self.chunk_buffers.evicted()
    }

    /// See [`ChunkBufferStore::shows_block_entities`].
    /// Whether the occlusion walk hides every section `info`'s box touches,
    /// padded a block for animation; sections below `min_section_y` count as
    /// hidden only if all others are.
    pub fn entity_occluded(
        &self,
        info: &pipelines::entity_renderer::EntityRenderInfo,
        min_section_y: i32,
    ) -> bool {
        let (lo, hi) = pipelines::entity_renderer::culling_box(info);
        // A block's pad for animation.
        self.box_occluded(lo - glam::DVec3::ONE, hi + glam::DVec3::ONE, min_section_y)
    }

    /// Eternal: whether the occlusion walk reaches none of the sections the
    /// box `lo..hi` touches, so terrain hides all of it.
    pub fn box_occluded(&self, lo: glam::DVec3, hi: glam::DVec3, min_section_y: i32) -> bool {
        let section = |v: f64| (v.floor() as i32) >> 4;
        for cx in section(lo.x)..=section(hi.x) {
            for cz in section(lo.z)..=section(hi.z) {
                let Some(mask) = self.chunk_visibility.get(&ChunkPos::new(cx, cz)) else {
                    // A column the walk has no mask for counts as visible.
                    return false;
                };
                for sy in section(lo.y)..=section(hi.y) {
                    let index = sy - min_section_y;
                    if !(0..32).contains(&index) || mask & (1 << index) != 0 {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub fn chunk_section_shows_block_entities(&self, pos: ChunkPos, section: i32) -> bool {
        self.chunk_buffers.shows_block_entities(pos, section)
    }

    /// See [`ChunkBufferStore::starved_column`].
    #[cfg(feature = "test-harness")]
    pub fn starved_chunk_column(&self) -> Option<crate::position::ChunkPos> {
        self.chunk_buffers.starved_column(&self.ctx.device)
    }

    /// See [`ChunkBufferStore::compacting`].
    #[cfg(feature = "test-harness")]
    pub fn chunk_arenas_compacting(&self) -> bool {
        self.chunk_buffers.compacting()
    }

    /// See [`ChunkBufferStore::set_arena_limits`].
    #[cfg(feature = "test-harness")]
    pub fn set_chunk_arena_limits(&mut self, vertices: u32, max: usize) -> bool {
        self.wait_for_all_frames();
        self.chunk_buffers
            .set_arena_limits(&self.ctx.device, vertices, max)
    }

    /// Sections actually drawn after frustum culling (lags a few frames). The
    /// graph's occluded sections are omitted before the cull, so this also
    /// drops when occlusion hides geometry — useful for the F3 overlay.
    pub fn sections_drawn(&self) -> u32 {
        self.chunk_buffers.sections_drawn()
    }

    /// Push the CPU visibility graph's per-column visible-section masks to the
    /// chunk buffer store, which omits occluded sections from the GPU cull,
    /// and to the distant bounds, which follow what it draws.
    pub fn set_chunk_visibility(&mut self, vis: Arc<HashMap<ChunkPos, u32>>) {
        if let Some(distant) = &mut self.distant {
            distant.buffers.set_visibility(&self.ctx.device, &vis);
        }
        self.chunk_visibility = vis.clone();
        self.chunk_buffers.set_chunk_visibility(vis);
    }

    /// Arm a vanilla F2 screenshot; captured on the next presented frame.
    ///
    /// Eternal: drawn at 4K ([`BIG_SCREENSHOT`]) when the window is smaller:
    /// the frame draws offscreen at that size, from now so the frame's UI is
    /// laid out for it, and the size comes back once it's submitted.
    pub fn request_screenshot(&mut self) {
        self.screenshot.arm();
        let [width, height] = BIG_SCREENSHOT;
        if self.suspended
            || self.swapchain_dirty
            || self.swapchain.is_offscreen()
            || (self.width >= width && self.height >= height)
        {
            return;
        }
        self.ctx.device.wait_idle();
        match self
            .swapchain
            .begin_offscreen(&self.ctx.device, rhi::Extent { width, height })
        {
            Ok(()) => self.adopt_frame_size(),
            Err(error) => tracing::warn!("4K screenshot fell back to the window's size: {error}"),
        }
    }

    /// Eternal: after the offscreen screenshot frame is submitted, draws at
    /// the window's size again.
    fn end_big_screenshot(&mut self) {
        if !self.swapchain.is_offscreen() || self.screenshot.armed() {
            return;
        }
        self.ctx.device.wait_idle();
        self.swapchain.end_offscreen(&self.ctx.device);
        self.adopt_frame_size();
    }

    /// Eternal: the size-bound targets and the camera follow the swapchain's
    /// extent (the window's, or an offscreen frame's), as
    /// [`Self::recreate_swapchain`] sets them after a resize.
    fn adopt_frame_size(&mut self) {
        let extent = self.swapchain.extent;
        self.width = extent.width;
        self.height = extent.height;
        self.camera
            .set_aspect_ratio(self.width as f32 / self.height as f32);
        if let Some(distant) = &mut self.distant {
            distant.pipeline.drop_targets(&self.ctx.device);
        }
        self.entity_outline.resize(&self.ctx.device, extent);
        self.post_effects.resize(&self.ctx.device, extent);
        if let Some((_, Some(pack))) = &mut self.shader_pack {
            pack.resize(&self.ctx.device, extent);
        }
        self.menu_pipeline.set_blur_texture(
            &self.ctx.device,
            self.post_effects.blurred_texture(),
            self.post_effects.blurred_sampler(),
        );
    }

    /// [`Renderer::request_screenshot`], saved to `path`.
    #[cfg(feature = "test-harness")]
    pub fn request_screenshot_to(&mut self, path: std::path::PathBuf) {
        self.screenshot.arm_to(path);
    }

    /// Drain finished screenshots: `Ok(relative filename)` or `Err(message)`.
    /// The caller turns each into a chat line.
    pub fn take_screenshot_messages(&mut self) -> Vec<Result<String, String>> {
        self.screenshot.drain_results()
    }

    /// A screenshot capture or encode is still in flight.
    pub fn screenshot_saving(&self) -> bool {
        self.screenshot.saving()
    }

    pub fn wait_for_all_frames(&self) {
        self.frames.wait_all(&self.ctx.device);
    }

    /// Upload as many of a batch of chunk meshes as fit the frame's staging
    /// buffer, in a single coalesced transfer.
    pub fn upload_chunk_meshes(&mut self, meshes: &[ChunkMeshData]) -> chunk::buffer::ChunkUploads {
        self.chunk_buffers.set_eye(self.camera_render_position());
        self.chunk_buffers.upload_batch(&self.ctx.device, meshes)
    }

    pub fn remove_chunk_mesh(&mut self, pos: &ChunkPos) {
        self.chunk_buffers.remove(pos);
    }

    pub fn clear_chunk_meshes(&mut self) {
        self.wait_for_all_frames();
        self.chunk_buffers.clear();
    }

    /// Newly meshed distant terrain sections
    /// ([`distant::gpu::DistantBuffers::upload`]).
    pub fn upload_distant(
        &mut self,
        updates: impl IntoIterator<Item = distant::worker::DistantUpdate>,
    ) {
        if let Some(distant) = &mut self.distant {
            distant.buffers.upload(updates);
        }
    }

    /// The distant sections the last frame's traversal asked for, and those
    /// it dropped ([`distant::gpu::DistantBuffers::take_requests`]).
    pub fn take_distant_requests(
        &mut self,
    ) -> (
        Vec<distant::section::SectionKey>,
        Vec<distant::section::SectionKey>,
    ) {
        self.distant
            .as_mut()
            .map(|distant| distant.buffers.take_requests())
            .unwrap_or_default()
    }

    /// Where distant terrain draws from and how far; `None` for not at all,
    /// which frees its GPU state until it next draws.
    pub fn set_distant_view(&mut self, view: Option<distant::gpu::View>) {
        let Some(view) = view else {
            if self.distant.is_some() {
                self.wait_for_all_frames();
                self.destroy_distant();
            }
            return;
        };
        let distant = match self.distant.take() {
            Some(distant) => distant,
            None => self.create_distant(),
        };
        self.distant.insert(distant).buffers.set_view(Some(view));
    }

    fn create_distant(&self) -> Distant {
        let device = &self.ctx.device;
        let mut buffers = distant::gpu::DistantBuffers::new(device, self.ctx.indirect_draw);
        let pipeline = pipelines::distant::DistantPipeline::new(
            device,
            self.swapchain.targets(),
            &self.lightmap,
            &buffers,
            self.ctx.indirect_draw.fragment_stores,
        );
        for (&pos, &(sections, min_section)) in &self.distant_columns {
            buffers.set_column_sections(device, pos, sections, min_section);
        }
        buffers.set_visibility(device, &self.chunk_visibility);
        Distant { buffers, pipeline }
    }

    fn destroy_distant(&mut self) {
        if let Some(mut distant) = self.distant.take() {
            distant.buffers.destroy(&self.ctx.device);
            distant.pipeline.destroy(&self.ctx.device);
        }
    }

    /// Which of column `pos`'s sections draw (a bit per section from
    /// `min_section` up), where distant terrain gives way to them.
    pub fn set_distant_column_sections(&mut self, pos: ChunkPos, sections: u32, min_section: i32) {
        if sections == 0 {
            self.distant_columns.remove(&pos);
        } else {
            self.distant_columns.insert(pos, (sections, min_section));
        }
        if let Some(distant) = &mut self.distant {
            distant
                .buffers
                .set_column_sections(&self.ctx.device, pos, sections, min_section);
        }
    }

    /// Drops all distant terrain and forgets every loaded chunk, for a new
    /// level.
    pub fn reset_distant(&mut self) {
        self.distant_columns.clear();
        if let Some(distant) = &mut self.distant {
            self.frames.wait_all(&self.ctx.device);
            distant.buffers.clear();
            distant.buffers.clear_bounds();
        }
    }

    /// Whether distant terrain is uploaded at block column `x`/`z`.
    #[cfg(feature = "test-harness")]
    pub fn has_distant_column(&self, x: i32, z: i32) -> bool {
        self.distant
            .as_ref()
            .is_some_and(|distant| distant.buffers.has_column(x, z))
    }

    /// Pages in the grayscale glyph atlas.
    #[cfg(feature = "test-harness")]
    pub fn font_atlas_layers(&self) -> u32 {
        self.menu_pipeline.font_atlas_layers()
    }

    /// Whether distant terrain can draw: on the vanilla terrain path, or
    /// (Eternal) through a shader pack's `dh_terrain`. Its GPU state is only
    /// worth holding while it can.
    pub fn distant_terrain_path(&self) -> bool {
        match &self.shader_pack {
            None => true,
            Some((_, built)) => built.as_ref().is_some_and(|p| p.has_distant()),
        }
    }

    /// Whether distant terrain out to `chunks` draws this frame: on, the
    /// vanilla terrain path drawing, and not the top-down benchmark view.
    fn distant_draws(&self, chunks: u32) -> bool {
        chunks > 0
            && self.distant.is_some()
            && self.distant_terrain_path()
            && self.camera.top_down().is_none()
    }

    /// The render distance the fog bands use, in chunks, and the scale of
    /// the ambient haze: pushed out to distant terrain's distance while it
    /// draws, so real chunks run into it without a wall of fog.
    fn distant_fog(&self, render_distance: u32, distant_terrain: u32) -> (u32, f32) {
        if !self.distant_draws(distant_terrain) {
            return (render_distance, 1.0);
        }
        let blocks = (distant_terrain * 16) as f32;
        (
            render_distance.max(distant_terrain),
            (blocks / AMBIENT_HAZE_END).max(1.0),
        )
    }

    /// Eternal: whether a shader pack is on, whose shadow pass draws what
    /// the camera can't see.
    pub fn shader_pack_on(&self) -> bool {
        self.shader_pack.is_some()
    }

    /// The block ids to mesh terrain for: the shader pack's while one can
    /// draw the world, else none for vanilla.
    pub fn pack_block_ids(&self) -> Option<Arc<crate::shaderpack::block_ids::BlockIds>> {
        self.shader_pack
            .as_ref()
            .filter(|_| self.camera.top_down().is_none())
            .map(|(pack, _)| Arc::clone(&pack.block_ids))
    }

    /// Eternal: the shader pack's `mc_Entity` of every block state
    /// ([`PackBlockIds`](crate::shaderpack::block_ids::PackBlockIds)) and the
    /// dimension's up-face shade, which its terrain shaders look up by each
    /// vertex's block: a pack turned on, switched or given new block tags
    /// meshes nothing again. Kept for a pack built later.
    pub fn set_pack_block_states(
        &mut self,
        states: Arc<crate::shaderpack::block_ids::PackBlockIds>,
    ) {
        if let Some((_, Some(runtime))) = &mut self.shader_pack {
            runtime.write_block_states(&self.ctx.device, &states);
        }
        self.pack_block_states = Some(states);
    }

    /// The block ids [`Self::set_pack_block_states`] last took the table
    /// from, to tell when the pack or its world changes.
    pub fn pack_block_states_source(
        &self,
    ) -> Option<&Arc<crate::shaderpack::block_ids::PackBlockIds>> {
        self.pack_block_states.as_ref()
    }

    pub fn render_assets(&self) -> &BlockRenderAssets {
        &self.render_assets
    }

    /// Eternal: the F3+B hitbox lines for this frame; empty clears them.
    pub fn set_hitbox_lines(&mut self, lines: &[crate::entity::hitbox_debug::Line]) {
        let eye = self.camera_render_position();
        self.hitbox_pipeline.set_world_lines(lines, eye);
    }

    pub fn update_chunk_borders(&mut self, min_y: i32, max_y: i32) {
        self.chunk_border_pipeline.update_lines(
            *self.camera.position,
            self.camera_render_position(),
            min_y,
            max_y,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_world(
        &mut self,
        block_render: BlockRenderView<'_>,
        window: &Window,
        hide_cursor: bool,
        overlay: Vec<MenuElement>,
        swing_progress: [f32; 2],
        use_anim: [Option<UseAnim>; 2],
        held_items: [Option<pomme_item::ItemStackData>; 2],
        item_uses: [Option<ItemUse>; 2],
        main_hand_right: bool,
        hand_light: LightLevels,
        shown_hands: HandRenderSelection,
        player_team_color: Option<u32>,
        render_first_person_hand: bool,
        destroy_info: Vec<(BlockPos, u32, BlockState)>, // Eternal: every breaker's
        block_outline: Option<(glam::DVec3, &'static [LocalBox])>,
        show_chunk_borders: bool,
        mut sky: SkyState,
        shadows: ShadowScene<'_>,
        moving_blocks: &[MovingBlockRender],
        entities: &[EntityRenderInfo],
        item_entities: &[pipelines::item_entity::ItemRenderInfo],
        block_entities: BlockEntityList<'_>,
        particles: &[ParticleQuad],
        nameplates: &[NameplateRenderInfo],
        signs: &[SignRenderInfo],
        weather: &[WeatherColumn],
        world_border: &crate::world::border::BorderRenderState,
        cloud_mode: CloudMode,
        render_distance: u32,
        distant_terrain: u32,
        player_preview: Option<PlayerPreview>,
        book_preview: Option<BookPreview>,
        entity_preview: Option<EntityPreview>,
        eyes_in_water: bool,
    ) -> Result<(), RendererError> {
        // Refresh the far plane before this frame's view/projection and fog.
        self.camera.set_render_distance(render_distance);
        let hands_held = held_items.each_ref().map(Option::is_some);
        let held_maps = held_items
            .each_ref()
            .map(|stack| stack.as_ref().and_then(crate::world::map::map_id));
        let hands = PlayerHands {
            stacks: &held_items,
            uses: item_uses,
            main_hand_right,
            team_color: player_team_color,
        };
        let preview_items = player_preview
            .is_some()
            .then(|| self.player_hand_items(&hands, false));
        let held_items = self.player_hand_items(&hands, true);
        self.entity_renderer.begin_frame();
        let item_entities = &*self.with_mob_layers(block_render, item_entities, entities);
        let entity_preview = entity_preview.map(|preview| self.with_preview_hands(preview));
        sky.fog_color = fog::fog_color(&sky, self.camera.forward(), render_distance);
        // Vanilla clears to the fog colour, which shows below the sky disc's
        // rim; underwater, the water fog colour.
        let [r, g, b] = if eyes_in_water {
            camera::WATER_FOG_COLOR
        } else {
            sky.fog_color.to_array()
        };
        self.render_frame(
            window,
            hide_cursor,
            [r, g, b, 1.0],
            RenderMode::World {
                block_render,
                overlay,
                swing_progress,
                use_anim,
                held_items,
                preview_items,
                hands_held,
                held_maps,
                main_hand_right,
                hand_light,
                shown_hands,
                player_team_color,
                render_first_person_hand,
                destroy_info,
                block_outline,
                show_chunk_borders,
                sky,
                shadows,
                moving_blocks,
                entities,
                item_entities,
                block_entities,
                particles,
                nameplates,
                signs,
                weather,
                world_border,
                cloud_mode,
                render_distance,
                distant_terrain,
                player_preview,
                book_preview,
                entity_preview,
                eyes_in_water,
            },
        )
    }

    /// `preview` with the items its entity holds (`ItemInHandLayer`), posed
    /// in the box.
    fn with_preview_hands(&mut self, preview: EntityPreview) -> EntityPreviewDraw {
        let poses = self
            .entity_renderer
            .hand_poses(&preview.info, glam::DVec3::ZERO);
        let hands = poses
            .into_iter()
            .flat_map(|poses| poses.into_iter().zip(preview.info.held_items.iter()))
            .enumerate()
            .filter_map(|(arm, (hand, held))| {
                let context = third_person_context(arm == 0);
                Some((
                    self.held_item(held.as_ref()?, &context, None)?,
                    arm == 0,
                    hand,
                ))
            })
            .collect();
        EntityPreviewDraw { preview, hands }
    }

    pub fn render_menu(
        &mut self,
        window: &Window,
        scroll: f32,
        elements: Vec<MenuElement>,
        cursor: (f32, f32),
        skin: Option<MenuSkin>,
    ) -> Result<(), RendererError> {
        self.render_frame(
            window,
            false,
            [0.0, 0.0, 0.0, 1.0],
            RenderMode::MainMenu {
                scroll,
                elements,
                cursor,
                skin,
            },
        )
    }

    pub fn prepare_resources(
        resources: &dyn ResourceManager,
    ) -> std::io::Result<PreparedResources> {
        Self::prepare_resource_inputs(resources).map(ResourceInputs::build)
    }

    /// Eternal: the half of [`Self::prepare_resources`] that reads the view
    /// (fast); [`ResourceInputs::build`] is the rest and may run on a worker.
    pub fn prepare_resource_inputs(
        resources: &dyn ResourceManager,
    ) -> std::io::Result<ResourceInputs> {
        async_reload::inputs(resources)
    }

    /// Can't fail, so a caller that already retired chunk geometry always gets
    /// it rebuilt.
    pub fn reload_assets(&mut self, font_sources: FontSources<'_>, prepared: PreparedResources) {
        let resources = font_sources.resources;
        let PreparedResources {
            menu_fonts,
            render_assets,
            model_inputs,
            atlas,
        } = prepared;
        self.ctx.device.wait_idle();

        self.render_assets = Arc::new(render_assets);

        self.item_entity_pipeline.clear_meshes(&self.ctx.device);
        // Eternal: its meshes and models are gone.
        self.held_memo.clear();
        // Eternal: custom animations stop; the new textures start theirs.
        custom_anim::clear(&self.ctx.device);
        self.atlas.destroy(&self.ctx.device);
        // TODO: a failed reload rolls back to the default packs, as
        // `Minecraft.clearResourcePacksOnError` does, instead of panicking.
        self.atlas =
            TextureAtlas::upload(&self.ctx.device, atlas).expect("failed to rebuild atlas");

        self.chunk_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        self.item_entity_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        self.gui_item_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        self.held_item_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        self.held_item_pipeline.reload_display(&model_inputs);
        self.particle_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        self.custom_geometry_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        // The pack binds the old atlas; it rebuilds on the next frame.
        if let Some((_, pack)) = &mut self.shader_pack
            && let Some(mut pack) = pack.take()
        {
            pack.destroy(&self.ctx.device);
        }
        self.entity_renderer
            .reload_armor_assets(&self.ctx.device, resources);

        self.reload_fixed_assets(resources, menu_fonts);
        self.reload_glint(resources);

        self.reload_fonts(font_sources);

        warm_item_meshes(
            &self.ctx.device,
            &mut self.item_entity_pipeline,
            &self.atlas.uv_map,
            &self.render_assets,
        );

        // GUI item slots cache fully rendered pixels. Releasing their keys is
        // enough: reused slots are marked stale and cleared before rebaking.
        self.gui_item_atlas.invalidate_all();

        tracing::info!("Assets reloaded");
    }

    /// The caller has made the device idle and retired atlas-dependent draws.
    fn reload_fixed_assets(
        &mut self,
        resources: &dyn ResourceManager,
        menu_fonts: PreparedFontAtlas,
    ) {
        let device = &self.ctx.device;
        let targets = self.swapchain.targets();
        self.sky_pipeline.destroy(device);
        self.sky_pipeline = SkyPipeline::new(device, targets, resources);
        self.weather_pipeline.destroy(device);
        self.weather_pipeline = WeatherPipeline::new(device, targets, resources, &self.lightmap);
        self.world_border_pipeline.destroy(device);
        self.world_border_pipeline =
            pipelines::world_border::WorldBorderPipeline::new(device, targets, resources);
        self.custom_geometry_pipeline
            .reload_textures(device, resources);
        self.map_pipeline.reload_textures(device, resources);
        self.cloud_pipeline.destroy(device);
        self.cloud_pipeline = CloudPipeline::new(device, targets, resources);
        self.block_overlay_pipeline.destroy(device);
        self.block_overlay_pipeline = BlockOverlayPipeline::new(device, targets, resources);
        // Eternal: placed heads keep the skins that were downloaded.
        let head_skins = self.block_entity_pipeline.take_head_skins();
        self.block_entity_pipeline.destroy(device);
        self.block_entity_pipeline =
            BlockEntityPipeline::new(device, targets, resources, &self.lightmap);
        self.block_entity_pipeline.restore_head_skins(head_skins);
        self.entity_shadow_pipeline.destroy(device);
        self.entity_shadow_pipeline = EntityShadowPipeline::new(device, targets, resources);
        self.book_preview.destroy(device);
        self.book_preview = BookPreviewPipeline::new(device, targets, resources);
        self.entity_renderer.reload_textures(device, resources);
        self.panorama_pipeline.reload_cubemap(
            device,
            pipelines::panorama::resolve_panorama_faces(resources),
        );
        self.menu_pipeline
            .reload_resource_images(resources, device, menu_fonts);
        self.item_entity_pipeline
            .reload_core_shaders(device, resources);
        // Eternal: MineTanki's `rendertype_lines` leaves the outline of the
        // block the camera is in unexpanded, so it shows nothing.
        self.core_lines_hide_camera_block =
            pipelines::core_gui::overridden(resources, "rendertype_lines");
        if !self.hand_pipeline.has_profile_skin() {
            self.show_default_skin(resources);
        }
    }

    /// A theme switch: theme packs only alias the panorama faces, and the
    /// Bedrock title sprites may have arrived with it, so nothing else that was
    /// built from the view changes.
    pub fn reload_theme_assets(&mut self, resources: &dyn ResourceManager) {
        let device = &self.ctx.device;
        self.panorama_pipeline.reload_cubemap(
            device,
            pipelines::panorama::resolve_panorama_faces(resources),
        );
        self.menu_pipeline.reload_sprite_atlas(resources, device);
    }

    /// Vanilla `FontManager.updateOptions`: only the font sets change.
    pub fn reload_fonts(&mut self, font_sources: FontSources<'_>) {
        self.font_options = font_sources.options;
        // Eternal: the old font textures are retired, not waited out.
        if let Err(error) = self.menu_pipeline.reload_minecraft_fonts(
            &self.ctx.device,
            font_sources,
            &mut self.retired,
        ) {
            tracing::warn!("Keeping previous Minecraft fonts after reload failure: {error}");
        }
        self.world_text_pipeline.rebind_font_retiring(
            &self.ctx.device,
            self.menu_pipeline.mc_font_texture(),
            self.menu_pipeline.mc_font_color_texture(),
            self.menu_pipeline.mc_font_sampler(),
            &mut self.retired,
        );
    }

    pub fn set_skin_parts(&mut self, parts: u8) {
        self.skin_parts = parts;
    }

    /// Eternal: the first-person hands' `inverseArmHeight`, main hand first
    /// (`player::hand_height`).
    pub fn set_inverse_arm_heights(&mut self, heights: [f32; 2]) {
        self.inverse_arm_heights = heights;
    }

    pub fn trigger_skin_swing(&mut self) {
        self.skin_preview.trigger_swing();
    }

    /// Shows the local player's default skin, then starts downloading their
    /// own when they have a profile: vanilla `SkinManager` fetches skins
    /// asynchronously too, drawing `DefaultPlayerSkin.get(uuid)` until then.
    // TODO: vanilla draws the skin of the profile the server sent, so an
    // offline-mode server shows the default skin of its offline uuid; this
    // shows the account's own skin everywhere.
    // TODO: the app should start this lookup and hand the result over, as it
    // does for other players' skins, so the renderer needs no runtime.
    pub fn load_player_skin(
        &mut self,
        user: &crate::user::UserData,
        resources: &dyn ResourceManager,
        rt: &tokio::runtime::Runtime,
    ) {
        self.default_skin = crate::player::default_skin::index(&user.uuid);
        self.pending_skin = None;
        self.show_default_skin(resources);
        if !user.has_profile {
            return;
        }
        let uuid = user.uuid;
        let uuid_str = uuid.to_string().replace('-', "");
        let (tx, rx) = std::sync::mpsc::channel();
        rt.spawn(async move {
            let _ = tx.send(fetch_skin_texture(&uuid_str).await);
        });
        self.pending_skin = Some((uuid, rx));
    }

    fn show_default_skin(&mut self, resources: &dyn ResourceManager) {
        let slim = self.hand_pipeline.reload_default_skin(
            &self.ctx.device,
            resources,
            self.default_skin,
            &mut self.retired,
        );
        self.rebuild_skin_preview(slim);
    }

    /// Points the skin preview at the hand's skin, with its arm model. The
    /// old preview is retired, not waited out.
    fn rebuild_skin_preview(&mut self, slim: bool) {
        let preview = SkinPreviewPipeline::new(
            &self.ctx.device,
            self.swapchain.targets(),
            self.hand_pipeline.skin_texture(),
            self.hand_pipeline.skin_sampler(),
            slim,
        );
        let mut old = std::mem::replace(&mut self.skin_preview, preview);
        self.retired.defer(move |device| old.destroy(device));
    }

    fn apply_fetched_skin(&mut self) {
        let Some((uuid, rx)) = &self.pending_skin else {
            return;
        };
        let uuid = *uuid;
        let skin = match rx.try_recv() {
            Ok(skin) => skin,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("the skin download stopped".to_owned())
            }
        };
        self.pending_skin = None;
        match skin {
            Ok(skin) => {
                // Eternal: in-flight frames may still read the old skin, hand
                // mesh and preview; they are retired, not waited out.
                self.hand_pipeline
                    .reload_skin(&self.ctx.device, &skin, &mut self.retired);
                self.rebuild_skin_preview(skin.slim);
                self.update_player_entity_skin(&uuid, &skin);
            }
            Err(e) => tracing::warn!("Failed to load player skin: {e}"),
        }
    }

    pub fn update_player_entity_skin(&mut self, uuid: &uuid::Uuid, skin: &SkinData) {
        self.entity_renderer
            .update_player_skin(&self.ctx.device, uuid, skin, &mut self.retired);
    }

    pub fn remove_player_entity_skin(&mut self, uuid: &uuid::Uuid) {
        self.entity_renderer
            .remove_player_skin(uuid, &mut self.retired);
    }

    pub fn clear_player_entity_skins(&mut self) {
        self.entity_renderer.clear_player_skins(&mut self.retired);
    }

    pub fn update_favicon_atlas(&mut self, favicons: &[(String, Vec<u8>, u32)]) {
        // Eternal: the old atlas is retired, not waited out.
        self.menu_pipeline
            .update_favicon_atlas(&self.ctx.device, favicons, &mut self.retired);
    }

    /// Holds the skins player head items are drawn with, by head key.
    pub fn sync_head_skins<'a>(
        &mut self,
        heads: impl IntoIterator<Item = (&'a str, &'a [u8])>,
        invalidate_cached_items: bool,
    ) {
        // Eternal: the world's heads draw with the same skins.
        let heads: Vec<(&str, &[u8])> = heads.into_iter().collect();
        self.item_entity_pipeline.sync_head_skins(
            &self.ctx.device,
            heads.iter().copied(),
            &mut self.retired,
        );
        // Eternal: and so do the heads placed as blocks.
        self.block_entity_pipeline.sync_head_skins(
            &self.ctx.device,
            heads.iter().copied(),
            &mut self.retired,
        );
        self.gui_item_pipeline
            .sync_head_skins(&self.ctx.device, heads, &mut self.retired);
        if invalidate_cached_items {
            self.gui_item_atlas.invalidate_all();
        }
    }

    /// Player faces reuse the string-keyed favicon atlas, which holds only
    /// the last upload; the menu sends faces and favicons together
    /// (`MainMenu::menu_atlas_images`).
    pub fn update_face_atlas(&mut self, faces: &[(String, Vec<u8>, u32)]) {
        self.update_favicon_atlas(faces);
    }

    /// The inline objects the menu text drew since the last call.
    pub fn drain_drawn_inline_objects(
        &mut self,
    ) -> std::collections::hash_map::Drain<'_, String, eternal_text::text::InlineObject> {
        self.menu_pipeline.geometry.drain_drawn_inline_objects()
    }

    /// Points an animated inline object at the frame showing now.
    pub fn set_inline_object_frame(&mut self, key: &str, frame_key: &str) {
        self.menu_pipeline
            .geometry
            .set_inline_object_frame(key, frame_key);
    }

    pub fn menu_text_width(&self, text: &str, scale: f32) -> f32 {
        self.menu_pipeline.geometry.text_width(text, scale)
    }

    /// The local player's main and offhand stacks, drawn in first or third
    /// person.
    fn player_hand_items(
        &mut self,
        hands: &PlayerHands<'_>,
        first_person: bool,
    ) -> [Option<pipelines::held_item::HeldItemInfo>; 2] {
        [0, 1].map(|hand| {
            let main = hand == 0;
            let holder = ItemHolder {
                using: hands.uses[hand],
                selected: main,
                right_handed: hands.main_hand_right,
                fishing: self.local_fishing_hand == Some(hand),
            };
            let display = DisplayContext::hand(first_person, hands.main_hand_right == main);
            let context = ItemContext::new(display, Some(holder));
            self.held_item(hands.stacks[hand].as_ref()?, &context, hands.team_color)
        })
    }

    /// A stack to draw in `context`, its mesh loaded, or none for a stack
    /// that draws nothing; `team_color` is its holder's, for `team` tints.
    fn held_item(
        &mut self,
        stack: &pomme_item::ItemStackData,
        context: &ItemContext,
        team_color: Option<u32>,
    ) -> Option<pipelines::held_item::HeldItemInfo> {
        let resolved = self.render_assets.resolve_item(stack, context)?;
        let model = resolved.model;
        let item_tints = self
            .render_assets
            .item_tint_palette(&model, Some(stack), team_color);
        let has_3d_model = self.ensure_item_mesh(&model).is_block_model;
        // Eternal: a player head in the world draws with its owner's skin.
        let model = self.with_head_skin(stack, model);
        Some(pipelines::held_item::HeldItemInfo {
            display: resolved.display,
            model,
            item_tints,
            has_3d_model,
            charged_crossbow: crate::player::interaction::is_charged_crossbow(stack),
            shield: stack.kind == pomme_registry::builtin::ItemKind::Shield,
            glint: pipelines::item_glint::has_foil(stack),
        })
    }

    /// `item_entities` plus the items `entities` hold (vanilla
    /// `ItemInHandLayer`) and their block layers, which draw with them.
    // TODO: the holder's team colour for `team` tints.
    fn with_mob_layers<'a>(
        &mut self,
        block_render: BlockRenderView<'_>,
        item_entities: &'a [pipelines::item_entity::ItemRenderInfo],
        entities: &[EntityRenderInfo],
    ) -> std::borrow::Cow<'a, [pipelines::item_entity::ItemRenderInfo]> {
        let anchor = self.camera_anchor();
        let mut items = std::borrow::Cow::Borrowed(item_entities);
        // Eternal: the player seen from their own eyes is passed for a shader
        // pack's shadow only; their body isn't drawn, so neither is what
        // they hold (the first-person hand draws that).
        let entities = entities.iter().filter(|info| {
            info.pack_shadow != pipelines::entity_renderer::PackShadow::FirstPersonPlayer
        });
        for info in entities.clone() {
            let Some(block) = info
                .layer_block
                .and_then(|state| self.block_model(block_render, state))
            else {
                continue;
            };
            let (poses, overlay) = self.entity_renderer.block_layer_poses(info, anchor);
            for pose in poses {
                items
                    .to_mut()
                    .push(block.submit(pose, info.light, overlay, info.outline_color));
            }
        }
        // Eternal: each stack resolved once (`held_memo`), not every frame.
        let mut memo = std::mem::take(&mut self.held_memo);
        let holders = entities
            .clone()
            .filter(|info| info.held_items.iter().any(Option::is_some));
        for info in holders {
            let Some(hands) = self.entity_renderer.hand_poses(info, anchor) else {
                continue;
            };
            for (arm, held) in info.held_items.iter().enumerate() {
                let Some(stack) = held else {
                    continue;
                };
                let mut context = third_person_context(arm == 0);
                // Eternal: the rod it fishes with draws cast.
                if let Some(holder) = &mut context.holder {
                    holder.fishing = info.fishing_arm == Some(arm);
                }
                let Some(item) = self.memo_held(&mut memo, stack, &context) else {
                    continue;
                };
                items.to_mut().push(pipelines::item_entity::ItemRenderInfo {
                    item_name: item.name,
                    outline_color: info.outline_color,
                    tints: item.tints,
                    model_matrix: hands[arm] * item.display,
                    light: info.light,
                    overlay: pipelines::entity_renderer::NO_OVERLAY,
                    glint: item.glint,
                });
            }
        }
        // Eternal: `CustomHeadLayer`, which Pomme left out: a worn skull, or
        // an item in its `head` display (Hypixel's minions and pets are
        // armor stands wearing player heads).
        for info in entities {
            let Some(stack) = &info.head_item else {
                continue;
            };
            let context = ItemContext::new(DisplayContext::Head, None);
            let Some(item) = self.memo_held(&mut memo, stack, &context) else {
                continue;
            };
            let Some(pose) = self
                .entity_renderer
                .head_item_pose(info, anchor, item.skull)
            else {
                continue;
            };
            let model_matrix = if item.skull {
                pose
            } else {
                pose * item.display
            };
            items.to_mut().push(pipelines::item_entity::ItemRenderInfo {
                item_name: item.name,
                outline_color: info.outline_color,
                tints: item.tints,
                model_matrix,
                light: info.light,
                overlay: pipelines::entity_renderer::NO_OVERLAY,
                glint: item.glint,
            });
        }
        self.held_memo = memo;
        items
    }

    /// Eternal: `model`, or for a profiled player head whose skin has
    /// arrived, the head mesh drawn with that skin.
    fn with_head_skin(&self, stack: &pomme_item::ItemStackData, model: String) -> String {
        crate::player::head_profile::HeadProfile::of_stack(stack)
            .and_then(|profile| {
                profile
                    .skin_keys()
                    .find(|key| self.item_entity_pipeline.has_head_skin(key))
            })
            .map_or(model, |key| {
                format!("{}{key}", pipelines::item_entity::HEAD_SKIN_ITEM_PREFIX)
            })
    }

    /// Menu text width in the SGA (`minecraft:alt`) glyphs.
    pub fn menu_text_width_sga(&self, text: &str, scale: f32) -> f32 {
        self.menu_pipeline.geometry.mc_text_width_sga(text, scale)
    }

    pub fn menu_spans_width(&self, spans: &[eternal_text::text::TextSpan], scale: f32) -> f32 {
        self.menu_pipeline.geometry.spans_width(spans, scale)
    }

    /// Eternal: uploads the maps that are new or changed.
    pub fn sync_maps(&mut self, maps: &crate::world::map::MapStore) {
        self.map_pipeline
            .sync(&self.ctx.device, maps, &mut self.retired);
    }

    /// Eternal: whether map `id`'s picture is loaded.
    pub fn has_map(&self, id: i32) -> bool {
        self.map_pipeline.has_picture(id)
    }

    /// Eternal: `MapRenderer.submit` for a framed map under `pose`.
    pub fn push_map(
        &self,
        quads: &mut Vec<pipelines::map::MapQuad>,
        pose: Mat4,
        id: i32,
        light: LightLevels,
    ) {
        self.map_pipeline.push_map(quads, pose, id, true, light);
    }

    /// Eternal: what held maps draw this frame, vanilla
    /// `submitArmWithItem`'s map branch: two-handed when the main hand holds
    /// it and the offhand nothing, else in its own hand.
    fn held_map_scene(
        &self,
        held_maps: [Option<i32>; 2],
        hands_held: [bool; 2],
        swing_progress: [f32; 2],
        main_hand_right: bool,
        light: LightLevels,
        shown: [bool; 2],
    ) -> pipelines::held_map::HeldMapScene {
        use pipelines::held_map::{HeldMap, one_handed, two_handed};
        let mut scene = pipelines::held_map::HeldMapScene::default();
        let x_rot = self.camera.look_dir.x_rot_deg();
        for hand in 0..2 {
            let Some(id) = held_maps[hand].filter(|_| shown[hand]) else {
                continue;
            };
            let map = HeldMap {
                id,
                main_hand: hand == 0,
                right_arm: main_hand_right == (hand == 0),
                swing: swing_progress[hand],
                inverse_arm_height: self.inverse_arm_heights[hand],
            };
            if map.main_hand && !hands_held[1] {
                two_handed(&mut scene, &self.map_pipeline, &map, x_rot, light);
            } else {
                one_handed(&mut scene, &self.map_pipeline, &map, light);
            }
        }
        scene
    }

    /// Eternal: the framed maps the next world frame draws.
    /// Eternal: an empty list that kept last frame's room, to fill with the
    /// framed maps and hand back to [`Self::set_map_quads`].
    pub fn take_map_quads_scratch(&mut self) -> Vec<pipelines::map::MapQuad> {
        std::mem::take(&mut self.map_quads_spare)
    }

    pub fn set_map_quads(&mut self, quads: Vec<pipelines::map::MapQuad>) {
        self.map_quads = quads;
    }

    /// The custom geometry the next world frame draws, and its
    /// `Globals.GameTime`.
    pub fn set_custom_geometry(
        &mut self,
        quads: Vec<pipelines::custom_geometry::CustomQuad>,
        game_time: f32,
    ) {
        self.custom_quads = (quads, game_time);
    }

    /// Hands the next world frame its text displays.
    pub fn set_text_displays(
        &mut self,
        displays: Vec<pipelines::text_display::TextDisplayRenderInfo>,
    ) {
        self.text_displays = displays;
    }

    pub fn has_custom_texture(&self, texture: &pipelines::custom_geometry::CustomTexture) -> bool {
        self.custom_geometry_pipeline.has_texture(texture)
    }

    /// `stack`'s mesh key, tints and display transform in `context`; none
    /// when it draws nothing.
    pub fn item_context_draw(
        &mut self,
        stack: &pomme_item::ItemStackData,
        context: DisplayContext,
    ) -> Option<(std::sync::Arc<str>, std::sync::Arc<[u32]>, glam::Mat4)> {
        // Eternal: resolved once per stack and context (`draw_memo`).
        if let Some(draw) = self.item_entity_pipeline.draw_memo().item(stack, context) {
            return draw;
        }
        let draw = self
            .held_item(stack, &ItemContext::new(context, None), None)
            .map(|item| {
                let display = self.held_item_pipeline.context_display(&item, context);
                (
                    item.model.into(),
                    item.item_tints.into(),
                    display.to_matrix(),
                )
            });
        self.item_entity_pipeline
            .draw_memo()
            .remember_item(stack, context, &draw);
        draw
    }

    /// Local item-mesh classification and bounds used by dropped-item layout.
    pub fn item_mesh_info(&self, name: &str) -> Option<pipelines::item_entity::ItemMeshInfo> {
        self.item_entity_pipeline.mesh_info(name)
    }

    /// `BlockModelResolver.update`: `state`'s model as an entity draws it,
    /// picked as from seed 42, or its `BuiltInBlockModels` one; `None` for a
    /// state without one.
    // TODO: the other built-in models: a double chest's halves, shulker boxes,
    // beds, banners, signs, heads, conduits and decorated pots draw nothing.
    pub fn block_model(
        &mut self,
        view: BlockRenderView<'_>,
        state: pomme_block::BlockState,
    ) -> Option<pipelines::item_entity::BlockModel> {
        let table = view.block_state_table();
        // Eternal: resolved once per state (`draw_memo`).
        let memo_key = (table.version(), u32::from(state.id()));
        if let Some(model) = self
            .item_entity_pipeline
            .draw_memo()
            .block(memo_key.0, memo_key.1)
        {
            return model;
        }
        let model = self.block_model_uncached(view, state);
        self.item_entity_pipeline
            .draw_memo()
            .remember_block(memo_key.0, memo_key.1, &model);
        model
    }

    fn block_model_uncached(
        &mut self,
        view: BlockRenderView<'_>,
        state: pomme_block::BlockState,
    ) -> Option<pipelines::item_entity::BlockModel> {
        let table = view.block_state_table();
        let data = table.block_state_data(state);
        // Eternal: every single chest, in its item's mesh (see
        // `world::block::chest_items`); upstream drew only the normal one.
        if let Some(kind) = crate::world::block_entity::rendered_kind(data.id())
            && matches!(
                kind,
                pomme_registry::builtin::BlockEntityKind::Chest
                    | pomme_registry::builtin::BlockEntityKind::TrappedChest
                    | pomme_registry::builtin::BlockEntityKind::EnderChest
            )
            && matches!(data.properties().get("type"), None | Some("single"))
        {
            let y_rot = pipelines::block_entity::yaw_for_block(kind, data.properties());
            return Some(self.chest_model(data.id(), y_rot));
        }
        let mesh: Arc<str> = format!("block_state/{}/{}", table.version(), state.id()).into();
        let seed = crate::world::block::render_assets::ModelSeed::Fixed(42);
        let quads = view.model_quads(state, seed)?;
        self.item_entity_pipeline.ensure_quads_mesh(
            &self.ctx.device,
            &mesh,
            quads.iter().copied(),
            &self.atlas.uv_map,
        );
        let tints = view.display_tints(state, &quads).into();
        let emitted = if data.render().emissive_rendering {
            LightLevels::FULL_BRIGHT
        } else {
            LightLevels::new(0, data.light_props().emission)
        };
        Some(pipelines::item_entity::BlockModel {
            mesh,
            emitted,
            tints,
            transform: Mat4::IDENTITY,
        })
    }

    /// `BuiltInBlockModels.createChest` for a single chest facing `y_rot`:
    /// the chest item's mesh (`ChestSpecialRenderer`, latch to the south),
    /// turned by `ChestRenderer.modelTransformation`.
    // Eternal: `block` picks the chest item's mesh, the normal chest's when
    // it has none.
    fn chest_model(&mut self, block: &str, y_rot: f32) -> pipelines::item_entity::BlockModel {
        let mesh = if self.render_assets.get_item_model(block).is_some() {
            block
        } else {
            CHEST_MESH
        };
        self.ensure_item_mesh(mesh);
        let center = Vec3::new(0.5, 0.0, 0.5);
        pipelines::item_entity::BlockModel {
            mesh: mesh.into(),
            emitted: LightLevels::new(0, 0),
            tints: Arc::from([]),
            transform: Mat4::from_translation(center)
                * Mat4::from_rotation_y((-y_rot).to_radians())
                * Mat4::from_translation(-center),
        }
    }

    /// `BlockModelResolver.updateForItemFrame`: the frame's model, from its
    /// fake block state's `map=false` variant.
    // TODO: `map=true` once the client keeps maps.
    pub fn item_frame_model(
        &mut self,
        glow: bool,
        map: bool,
    ) -> pipelines::item_entity::BlockModel {
        // Eternal: made once (`draw_memo`).
        if let Some(model) = self.item_entity_pipeline.draw_memo().frame(glow, map) {
            return model;
        }
        let mesh = crate::world::block::model::item_frame_model_key(glow, map);
        self.ensure_item_mesh(mesh);
        let model = pipelines::item_entity::BlockModel {
            mesh: mesh.into(),
            emitted: LightLevels::new(0, 0),
            tints: Arc::from([]),
            transform: Mat4::IDENTITY,
        };
        self.item_entity_pipeline
            .draw_memo()
            .remember_frame(glow, map, &model);
        model
    }

    pub fn ensure_item_mesh(&mut self, name: &str) -> pipelines::item_entity::ItemMeshInfo {
        if let Some(info) = self.item_entity_pipeline.mesh_info(name) {
            return info;
        }
        // Eternal: combination meshes this one pushes out.
        for buffer in self.item_entity_pipeline.take_evicted() {
            self.retired.defer(move |device| buffer.destroy(device));
        }
        let is_block_model = if let Some(model) = self.render_assets.get_item_model(name) {
            self.item_entity_pipeline.ensure_mesh(
                &self.ctx.device,
                name,
                &model,
                &self.atlas.uv_map,
            );
            true
        } else {
            self.item_entity_pipeline.ensure_flat_mesh(
                &self.ctx.device,
                name,
                &self.render_assets.flat_item_layers(name),
                &self.atlas.uv_map,
            );
            false
        };
        // Read back the real bounds; fall back to full-cube / flat defaults if
        // the mesh baked empty (missing asset) — nothing renders for it anyway.
        self.item_entity_pipeline
            .mesh_info(name)
            .unwrap_or(pipelines::item_entity::ItemMeshInfo {
                is_block_model,
                bounds_min: if is_block_model {
                    glam::Vec3::splat(-0.5)
                } else {
                    glam::Vec3::new(-0.5, -0.5, -1.0 / 32.0)
                },
                bounds_max: if is_block_model {
                    glam::Vec3::splat(0.5)
                } else {
                    glam::Vec3::new(0.5, 0.5, 1.0 / 32.0)
                },
            })
    }

    fn render_frame(
        &mut self,
        window: &Window,
        hide_cursor: bool,
        clear_color: [f32; 4],
        mut mode: RenderMode<'_>,
    ) -> Result<(), RendererError> {
        if self.suspended {
            return Ok(());
        }
        self.apply_fetched_skin();
        if self.swapchain_dirty {
            self.recreate_swapchain()?;
        }

        let frame = self.frames.index();
        // Eternal: a frame that failed halfway left Render Scale's image in.
        self.swapchain.leave_scaled();

        let t_fence = std::time::Instant::now();
        self.frames.wait(&self.ctx.device)?;
        let fence_ms = t_fence.elapsed().as_secs_f32() * 1000.0;

        // Eternal: the title panorama only takes video memory in the menus.
        match mode {
            RenderMode::World { .. } => self.panorama_pipeline.park(&self.ctx.device),
            RenderMode::MainMenu { .. } => self.panorama_pipeline.unpark(&self.ctx.device),
        }
        self.last_timings.gpu = self
            .gpu_timer
            .as_ref()
            .map(|timer| timer.read(&self.ctx.device, frame))
            .unwrap_or_default();

        // Fence signalled: reclaim chunk slices the GPU is now provably done
        // with, and read back any screenshot copy recorded for this frame
        // index.
        self.chunk_buffers.begin_frame(&self.ctx.device);
        self.chunk_pipeline.begin_frame(&self.ctx.device);
        // Eternal: likewise the skins and heads no longer drawn.
        self.retired.tick(&self.ctx.device);
        if let Some(distant) = &mut self.distant {
            distant.buffers.begin_frame(&self.ctx.device, frame);
        }
        self.screenshot.collect_ready(frame, &self.ctx.device);

        let t_acquire = std::time::Instant::now();
        let (image_index, suboptimal) =
            match self.frames.acquire(&self.ctx.device, &self.swapchain)? {
                rhi::Acquired::Image { index, suboptimal } => (index, suboptimal),
                rhi::Acquired::OutOfDate => {
                    self.swapchain_dirty = true;
                    return Ok(());
                }
            };
        self.swapchain_dirty |= suboptimal && self.swapchain.surface_resized(&self.ctx);
        let acquire_ms = t_acquire.elapsed().as_secs_f32() * 1000.0;

        if let RenderMode::World {
            ref sky,
            render_distance,
            distant_terrain,
            eyes_in_water,
            ..
        } = mode
        {
            let (fog_distance, haze_scale) = self.distant_fog(render_distance, distant_terrain);
            let uniform =
                CameraUniform::new(&self.camera, sky, fog_distance, eyes_in_water, haze_scale)
                    // Eternal: Dynamic Lights.
                    .with_dynamic_lights(&self.dynamic_lights);
            if let Some(distant) = &mut self.distant {
                distant.pipeline.update_camera(frame, &uniform);
            }
            self.chunk_pipeline.update_camera(frame, &uniform);
            self.block_overlay_pipeline.update_camera(frame, &uniform);
            self.block_outline_pipeline.update_camera(frame, &uniform);
            self.entity_renderer.update_camera(frame, &uniform);
            self.entity_shadow_pipeline.update_camera(frame, &uniform);
            self.block_entity_pipeline.update_camera(frame, &uniform);
            self.chunk_border_pipeline.update_camera(frame, &uniform);
            self.hitbox_pipeline.update_camera(frame, &uniform);
            self.item_entity_pipeline.update_camera(frame, &uniform);
            // Eternal: what a pack's core item program reads.
            {
                let (view, projection) = self.camera.pack_matrices();
                let anchor = self.camera.anchor();
                self.item_entity_pipeline
                    .set_core_frame(pipelines::core_item::CoreItemFrame {
                        view,
                        projection,
                        eye: self.camera.eye_from_anchor(),
                        anchor: [anchor.x as i32, anchor.y as i32, anchor.z as i32],
                        fog: uniform.core_fog(),
                        game_time: self.menu_pipeline.core_game_time(),
                        screen: [
                            self.swapchain.extent.width as f32,
                            self.swapchain.extent.height as f32,
                        ],
                    });
            }
            self.weather_pipeline.update_camera(frame, &uniform);
            self.world_border_pipeline.update_camera(frame, &uniform);
            self.custom_geometry_pipeline.update_camera(frame, &uniform);
            self.map_pipeline.update_camera(frame, &uniform);
            self.particle_pipeline.update_camera(frame, &uniform);
            self.world_text_pipeline.update_camera(frame, &uniform);
            self.cloud_pipeline.update_camera(frame, &uniform);
        }

        if hide_cursor {
            window.set_cursor_visible(false);
        }

        let encoder = self.frames.begin(&self.ctx.device)?;
        if let Some(timer) = &mut self.gpu_timer {
            timer.begin_frame(&encoder, frame);
        }
        self.atlas.record_animation_upload(&encoder, frame);
        // Eternal: custom animations of entity and other standalone textures.
        custom_anim::record_standalone(&encoder, frame);
        if let Some(distant) = &mut self.distant {
            distant.buffers.record_model_upload(&encoder, frame);
            distant
                .buffers
                .record_uploads(&self.ctx.device, &encoder, frame);
        }
        self.lightmap.record(&self.ctx.device, &encoder);
        self.gpu_stamp(&encoder, frame, "uploads");

        // Eternal: Render Scale draws the world into an image of its own.
        let scaled = matches!(&mode, RenderMode::World { .. }) && self.begin_scaled_world(&encoder);
        let mut scissor = rhi::Rect::covering(self.swapchain.extent);

        if matches!(&mode, RenderMode::World { .. }) {
            let frustum = self.camera.frustum_planes();
            // The eye (including the third-person offset) is the origin the
            // chunk vertex shader renders relative to, so the cull must use it
            // too.
            self.chunk_buffers.dispatch_cull(
                &encoder,
                frame,
                &frustum,
                self.camera.anchor(),
                self.camera_render_position(),
            );
            self.gpu_stamp(&encoder, frame, "cull");
            self.last_timings.sections = self.chunk_buffers.sections_drawn();
            self.last_timings.triangles = self.chunk_buffers.triangles_drawn();
        }

        let player_team_color = match &mode {
            RenderMode::World {
                player_team_color, ..
            } => *player_team_color,
            RenderMode::MainMenu { .. } => None,
        };
        let menu_elements: &mut [MenuElement] = match &mut mode {
            RenderMode::World { overlay, .. } => overlay.as_mut_slice(),
            RenderMode::MainMenu { elements, .. } => elements.as_mut_slice(),
        };
        // Eternal: the collections come out of the renderer for the frame and
        // go back after the menu mesh is built.
        let mut scratch = std::mem::take(&mut self.gui_item_scratch);
        scratch.begin_frame();
        let unique_items = &mut scratch.unique_items;
        let mut add_item = |name: &str, tints: &[u32]| {
            unique_items
                .entry(pipelines::menu_overlay::item_icon_atlas_key(name, tints))
                .or_insert_with(|| (name.to_owned(), tints.to_vec()));
        };
        for elem in menu_elements.iter_mut() {
            match elem {
                MenuElement::ItemIcon {
                    item_name,
                    item_stack,
                    owner,
                    item_tints,
                    ..
                } => {
                    let owner_team_color = owner.and(player_team_color);
                    // Eternal: the selected rod being fished with shows cast.
                    let owner = owner.map(|mut holder| {
                        holder.fishing = holder.selected && self.local_fishing_hand == Some(0);
                        holder
                    });
                    // Eternal: resolved once per stack, holder and team.
                    let assets = &self.render_assets;
                    let resolved = gui_icon_cache::resolve(
                        assets,
                        item_name,
                        item_stack.as_ref(),
                        owner,
                        owner_team_color,
                        || {
                            let model = assets.model_key(
                                item_name,
                                item_stack.as_ref(),
                                &ItemContext::new(DisplayContext::Gui, owner),
                            )?;
                            let tints = assets.item_tint_palette(
                                &model,
                                item_stack.as_ref(),
                                owner_team_color,
                            );
                            Some((model, tints))
                        },
                    );
                    let Some((model, tints)) = resolved else {
                        item_name.clear();
                        continue;
                    };
                    *item_name = model;
                    *item_tints = tints;
                    // A profiled player head bakes with the first of its skins
                    // that has arrived.
                    if let Some(profile) = item_stack
                        .as_ref()
                        .and_then(crate::player::head_profile::HeadProfile::of_stack)
                        && let Some(key) = profile
                            .skin_keys()
                            .find(|key| self.gui_item_pipeline.has_head_skin(key))
                    {
                        *item_name = format!("{HEAD_SKIN_ITEM_PREFIX}{key}");
                    }
                    // Eternal: a foil item's icon bakes with the glint.
                    if item_stack
                        .as_ref()
                        .is_some_and(pipelines::item_glint::has_foil)
                    {
                        item_name.push_str(pipelines::item_glint::GLINT_SUFFIX);
                    }
                    add_item(item_name, item_tints);
                }
                // Vanilla `ClientBundleTooltip` draws its contents with the
                // player as owner.
                // Eternal: and the shulker box's contents likewise.
                MenuElement::BundleTooltip {
                    items, item_icons, ..
                }
                | MenuElement::ShulkerTooltip {
                    items, item_icons, ..
                } => {
                    *item_icons = items
                        .iter()
                        .map(|item| {
                            let pomme_item::ItemStack::Present(data) = item else {
                                return (String::new(), Vec::new());
                            };
                            let Some(model) = self.render_assets.stack_model_key(
                                data,
                                &ItemContext::new(
                                    DisplayContext::Gui,
                                    Some(ItemHolder::RIGHT_HANDED),
                                ),
                            ) else {
                                return (String::new(), Vec::new());
                            };
                            let tints = self.render_assets.item_tint_palette(
                                &model,
                                Some(data),
                                player_team_color,
                            );
                            add_item(&model, &tints);
                            (model, tints)
                        })
                        .collect();
                }
                _ => {}
            }
        }

        let target_slot_px = pipelines::gui_item_atlas::slot_px_for_screen(
            self.swapchain.extent.width as f32,
            self.swapchain.extent.height as f32,
            self.font_options.uniform,
        );
        if target_slot_px != self.gui_item_atlas.slot_px() {
            // Eternal: no wait for the device. The same size atlas is
            // reused with every slot stale; a new size is cleared on this
            // frame's encoder and the old one retires.
            if self.gui_item_atlas.retarget(target_slot_px) {
                let atlas = pipelines::gui_item_atlas::GuiItemAtlas::new_on(
                    &self.ctx.device,
                    target_slot_px,
                    Some(&encoder),
                );
                self.menu_pipeline.set_item_atlas_retiring(
                    &self.ctx.device,
                    atlas.color_texture(),
                    atlas.sampler(),
                    &mut self.retired,
                );
                let mut old = std::mem::replace(&mut self.gui_item_atlas, atlas);
                self.retired.defer(move |device| old.destroy(device));
            }
            // The targets' formats are the same, so the pipelines stay.
            self.gui_item_pipeline
                .set_atlas_px(self.gui_item_atlas.atlas_px());
        }

        if !self.gui_item_atlas.has_space_for_all(unique_items)
            && !self.gui_item_atlas.reclaim_space_for(unique_items)
        {
            tracing::warn!(
                "gui_item_atlas: out of slots for {} unique items; some icons will not render",
                unique_items.len()
            );
        }
        use gui_item_scratch::BakeJob;
        let gui_item_scratch::GuiItemScratch {
            unique_items,
            atlas_uvs,
            bake_list,
        } = &mut scratch;
        for (key, (name, item_tints)) in unique_items.iter() {
            let (name, glint) = pipelines::item_glint::split_glint(name);
            let discard = pipelines::gui_item_atlas::is_animated_item(name) || glint;
            // Eternal: a model drawn past its slot gets the cells around it.
            let span = pipelines::gui_item::icon_span(self.render_assets.get_item_gui_transform(
                if name.starts_with(HEAD_SKIN_ITEM_PREFIX) {
                    "player_head"
                } else {
                    name
                },
            ));
            if let Some((slot, state)) = self.gui_item_atlas.get_or_allocate(key, discard, span) {
                let uv = self.gui_item_atlas.slot_uv(&slot);
                match atlas_uvs.get_mut(key) {
                    Some(old) => *old = uv,
                    None => {
                        atlas_uvs.insert(key.clone(), uv);
                    }
                }
                if !matches!(state, pipelines::gui_item_atlas::SlotState::Ready) {
                    if !name.starts_with(HEAD_SKIN_ITEM_PREFIX) {
                        self.ensure_item_mesh(name);
                    }
                    bake_list.push(BakeJob {
                        slot,
                        name: name.to_owned(),
                        item_tints: item_tints.clone(),
                        display: self.render_assets.get_item_gui_transform(
                            if name.starts_with(HEAD_SKIN_ITEM_PREFIX) {
                                "player_head"
                            } else {
                                name
                            },
                        ),
                        needs_clear: matches!(state, pipelines::gui_item_atlas::SlotState::Stale),
                        glint,
                    });
                }
            } else {
                // Out of slots: no icon, as before the UVs were kept across
                // frames (an old slot may hold another item now).
                atlas_uvs.remove(key);
            }
        }
        scratch.retain_on_screen();
        let bake_list = &scratch.bake_list;
        if !bake_list.is_empty() {
            let mut bake = self
                .gui_item_atlas
                .begin_bake_pass(&self.ctx.device, &encoder);
            let required_tint_colors = bake_list.iter().map(|job| job.item_tints.len()).sum();
            self.gui_item_pipeline.bind_for_bake_pass(
                &self.ctx.device,
                &mut bake,
                frame,
                // Eternal: and each glint copy.
                bake_list.len() + bake_list.iter().filter(|job| job.glint).count(),
                required_tint_colors,
            );
            for job in bake_list.iter() {
                if job.needs_clear {
                    self.gui_item_atlas.clear_slot_color(&bake, &job.slot);
                }
                bake.set_scissor_rect(self.gui_item_atlas.scissor_rect(&job.slot));
                let (sx, sy) = self.gui_item_atlas.slot_origin_pixels(&job.slot);
                if let Some(key) = job.name.strip_prefix(HEAD_SKIN_ITEM_PREFIX) {
                    self.gui_item_pipeline.bake_head_to_slot(
                        &bake,
                        frame,
                        &self.item_entity_pipeline,
                        sx,
                        sy,
                        self.gui_item_atlas.slot_px(),
                        key,
                        job.display,
                    );
                } else {
                    self.gui_item_pipeline.bake_to_slot(
                        &bake,
                        frame,
                        &self.item_entity_pipeline,
                        sx,
                        sy,
                        self.gui_item_atlas.slot_px(),
                        &job.name,
                        job.display,
                        &job.item_tints,
                    );
                }
                if job.glint {
                    self.gui_item_pipeline.bake_glint_to_slot(
                        &mut bake,
                        frame,
                        &self.item_entity_pipeline,
                        sx,
                        sy,
                        self.gui_item_atlas.slot_px(),
                        &job.name,
                        job.display,
                    );
                }
            }
            self.gui_item_atlas.end_bake_pass(&encoder, bake);
        }

        let frame_start = std::time::Instant::now();
        if let RenderMode::World {
            particles,
            nameplates,
            signs,
            held_maps,
            hands_held,
            swing_progress,
            main_hand_right,
            hand_light,
            shown_hands,
            render_first_person_hand,
            ..
        } = &mode
        {
            crate::particle_probe::time(crate::particle_probe::Phase::Prepare, || {
                self.particle_pipeline
                    .prepare(frame, &self.camera, particles)
            });
            // Eternal: framed maps, and a held one's arms, background and
            // picture.
            let held_scene = if *render_first_person_hand
                && self.camera.mode == camera::CameraMode::FirstPerson
                && self.camera.top_down().is_none()
            {
                self.held_map_scene(
                    *held_maps,
                    *hands_held,
                    *swing_progress,
                    *main_hand_right,
                    *hand_light,
                    [shown_hands.main, shown_hands.off],
                )
            } else {
                pipelines::held_map::HeldMapScene::default()
            };
            let aspect =
                self.swapchain.extent.width as f32 / (self.swapchain.extent.height as f32).max(1.0);
            let hand_view_proj = pipelines::hand::projection(aspect, self.camera.hud_fov_radians())
                * self.camera.view_effect_matrix();
            let map_quads = std::mem::take(&mut self.map_quads);
            self.map_pipeline.prepare(
                &self.ctx.device,
                frame,
                &map_quads,
                &held_scene.quads,
                hand_view_proj,
            );
            let mut map_quads = map_quads;
            map_quads.clear();
            self.map_quads_spare = map_quads;
            self.held_map_arms = held_scene.arms;
            let camera = (self.camera_render_position() - self.camera.anchor()).as_vec3();
            let (custom, game_time) = std::mem::take(&mut self.custom_quads);
            self.custom_geometry_pipeline.prepare(
                &self.ctx.device,
                frame,
                camera,
                &custom,
                game_time,
            );
            // Eternal: last frame's lists, emptied: rebuilt from nothing they
            // grew to megabytes, copying themselves over a dozen times.
            let mut text = std::mem::take(&mut self.world_text_scratch);
            text.clear();
            if let Some(glyph_map) = self.menu_pipeline.mc_glyph_map() {
                let anchor = self.camera.anchor();
                pipelines::nameplate::push_nameplates(
                    &mut text,
                    &self.camera,
                    self.camera_render_position(),
                    anchor,
                    glyph_map,
                    nameplates,
                );
                let camera_position = self.camera_render_position();
                pipelines::sign_text::push_signs(
                    &mut text,
                    &mut self.sign_layouts,
                    anchor,
                    camera_position,
                    glyph_map,
                    signs,
                );
                pipelines::text_display::push_text_displays(
                    &mut text,
                    camera,
                    glyph_map,
                    &std::mem::take(&mut self.text_displays),
                );
            }
            self.world_text_pipeline.prepare(frame, &text);
            self.world_text_scratch = text;
        }
        let menu_elements: &[MenuElement] = match &mode {
            RenderMode::World { overlay, .. } => overlay,
            RenderMode::MainMenu { elements, .. } => elements,
        };
        let PreparedMenu {
            portal,
            pre_blur,
            below,
            above,
        } = PreparedMenu::new(&mut self.menu_pipeline, menu_elements, &scratch.atlas_uvs);
        self.gui_item_scratch = scratch;
        if self.menu_pipeline.flush_glyph_uploads(
            &self.ctx.device,
            &encoder,
            frame,
            &mut self.retired,
        ) {
            // Eternal: retired, not waited out.
            self.world_text_pipeline.rebind_font_retiring(
                &self.ctx.device,
                self.menu_pipeline.mc_font_texture(),
                self.menu_pipeline.mc_font_color_texture(),
                self.menu_pipeline.mc_font_sampler(),
                &mut self.retired,
            );
        }
        let pack_drawn = self.render_pack_world(&encoder, frame, &mode);
        // Eternal: the pack's scene depth, for the text drawn over its final
        // pass.
        let pack_depth = pack_drawn
            && self
                .shader_pack
                .as_ref()
                .and_then(|(_, p)| p.as_ref())
                .is_some_and(|p| {
                    p.copy_depth_to(&encoder, self.swapchain.depth.handle());
                    true
                });

        // Depth kept past the pass: distant terrain draws against it in
        // passes of its own, then the frame goes on.
        let mut pass = encoder.begin_render_pass(
            &self.ctx.device,
            &self.swapchain.pass_keeping_depth(
                image_index,
                rhi::LoadOp::Clear(clear_color),
                if pack_depth {
                    rhi::LoadOp::Load
                } else {
                    rhi::LoadOp::Clear(1.0)
                },
            ),
        );

        let mut sw = self.swapchain.extent.width as f32;
        let mut sh = self.swapchain.extent.height as f32;

        match &mode {
            RenderMode::World {
                block_render,
                overlay: _,
                swing_progress,
                use_anim,
                held_items,
                preview_items,
                hands_held,
                held_maps,
                main_hand_right,
                hand_light,
                shown_hands,
                player_team_color: _,
                render_first_person_hand,
                destroy_info,
                block_outline,
                show_chunk_borders,
                sky,
                shadows,
                moving_blocks,
                entities,
                item_entities,
                block_entities,
                particles: _,
                nameplates: _,
                signs: _,
                weather,
                world_border,
                cloud_mode,
                render_distance,
                distant_terrain,
                player_preview,
                book_preview,
                entity_preview,
                eyes_in_water,
            } => {
                let cull_ms = if pack_drawn {
                    let mut vanilla_clouds = false;
                    if let Some((_, Some(pack))) = &mut self.shader_pack {
                        pack.draw_final(&self.ctx.device, &mut pass, frame);
                        vanilla_clouds = pack.vanilla_clouds();
                    }
                    // Eternal: packs that don't turn them off get vanilla's
                    // clouds, as with Iris.
                    if vanilla_clouds && !*eyes_in_water && !self.pack_drew_clouds {
                        self.cloud_pipeline.update_and_draw(
                            &mut pass,
                            frame,
                            &self.camera,
                            sky,
                            *cloud_mode,
                        );
                    }
                    // Eternal: what vanilla draws late, over the pack's final
                    // image against its depth (Iris draws these through
                    // `gbuffers_line` and `gbuffers_weather`): the block
                    // outline, rain and snow, chunk borders, hitboxes.
                    let outline = shown_outline(
                        &self.camera,
                        self.core_lines_hide_camera_block,
                        *block_outline,
                    )
                    .filter(|_| !self.pack_drew_outline);
                    if let Some((origin, boxes)) = outline {
                        let screen = [
                            self.swapchain.extent.width as f32,
                            self.swapchain.extent.height as f32,
                        ];
                        self.block_outline_pipeline
                            .draw(&mut pass, frame, boxes, origin, screen);
                    }
                    // Eternal: unless the pack drew them with its own program.
                    if !self.shader_pack.as_ref().is_some_and(|(_, p)| {
                        p.as_ref().is_some_and(|p| {
                            p.has_geometry(pipelines::shaderpack::PackGeometry::Weather)
                        })
                    }) {
                        self.weather_pipeline.update_and_draw(
                            &mut pass,
                            frame,
                            &self.camera,
                            sky,
                            weather,
                        );
                    }
                    if *show_chunk_borders {
                        self.chunk_border_pipeline.draw(&mut pass, frame);
                    }
                    self.hitbox_pipeline.draw(&mut pass, frame);
                    // Eternal: block-break cracks, over the final image against
                    // the pack's depth, unless its `gbuffers_damagedblock` drew
                    // them.
                    if !destroy_info.is_empty() && !self.pack_drew_cracks {
                        self.block_overlay_pipeline.draw_all(
                            &mut pass,
                            frame,
                            *block_render,
                            destroy_info,
                            self.camera.anchor(),
                        );
                    }
                    // Eternal: dropped and thrown items, over the final image
                    // against the pack's depth, until `gbuffers_*` draws them.
                    self.item_entity_pipeline.draw(
                        &self.ctx.device,
                        &mut pass,
                        frame,
                        item_entities,
                    );
                    // Eternal: holograms and name tags, over the final image.
                    self.world_text_pipeline.draw(&mut pass, frame);
                    // Last, as in vanilla: its walls write depth.
                    self.world_border_pipeline.update_and_draw(
                        &mut pass,
                        frame,
                        &self.camera,
                        world_border,
                        *render_distance as f32 * 16.0,
                    );
                    0.0
                } else {
                    // Vanilla water fog hides the sky dome and clouds; the
                    // framebuffer is cleared to the water fog color, so
                    // skipping them tints the view when looking up out of
                    // geometry.
                    let (fog_distance, _) = self.distant_fog(*render_distance, *distant_terrain);
                    if !*eyes_in_water {
                        self.sky_pipeline.update_and_draw(
                            &mut pass,
                            frame,
                            &self.camera,
                            sky,
                            fog_distance,
                        );
                    }
                    self.gpu_stamp(&encoder, frame, "sky");
                    let t_cull = std::time::Instant::now();
                    {
                        // Solid (no discard) first so it lays down depth and
                        // early-Z lets the front-to-back order reject occluded
                        // fragments; cutout after.
                        self.moving_block_buffers
                            .upload(&self.ctx.device, frame, moving_blocks);
                        // Eternal: each quad buffer bound for the vertex
                        // shader to read (`terrain_quad.glsl`).
                        let device = &self.ctx.device;
                        let chunk_pipeline = &mut self.chunk_pipeline;
                        for (layer, cutout) in [(Layer::Solid, false), (Layer::Cutout, true)] {
                            chunk_pipeline.bind(&mut pass, frame, cutout);
                            self.chunk_buffers.draw_indirect_with(
                                &pass,
                                frame,
                                layer,
                                View::Camera,
                                &mut |id, quads| {
                                    chunk_pipeline.bind_quads(device, &pass, id, quads)
                                },
                            );
                            self.moving_block_buffers.draw(
                                &pass,
                                frame,
                                layer,
                                &mut |id, quads| {
                                    chunk_pipeline.bind_quads(device, &pass, id, quads)
                                },
                            );
                        }
                    }
                    let cull_ms = t_cull.elapsed().as_secs_f32() * 1000.0;
                    self.gpu_stamp(&encoder, frame, "terrain");

                    let eye = self.camera_render_position();
                    let draws = self.distant_draws(*distant_terrain);
                    let mut distant = self.distant.as_mut().filter(|_| draws);
                    if let Some(distant) = &mut distant {
                        distant.buffers.update_roots(eye);
                    }
                    // Distant terrain draws after the chunks' solid and cutout
                    // passes: bounded by their depth, into its own image, then
                    // laid into the frame. Nothing to traverse means nothing
                    // to draw or request.
                    if let Some(distant) = distant.filter(|d| d.buffers.top_count() > 0) {
                        let extent = self.swapchain.extent;
                        pass.end();
                        distant.pipeline.render(
                            &self.ctx.device,
                            &encoder,
                            frame,
                            &mut distant.buffers,
                            &self.camera,
                            eye,
                            *render_distance,
                            pipelines::distant::FrameDepth::swapchain(
                                self.swapchain.depth.handle(),
                            ),
                            extent,
                            sky.cardinal_light.table(),
                            self.gpu_timer
                                .as_mut()
                                .filter(|_| pipelines::shaderpack::detail_stamps()),
                        );
                        pass = encoder.begin_render_pass(
                            &self.ctx.device,
                            &self.swapchain.pass_keeping_depth(
                                image_index,
                                rhi::LoadOp::Load,
                                rhi::LoadOp::Load,
                            ),
                        );
                        distant.pipeline.composite(
                            &mut pass,
                            frame,
                            &self.camera,
                            (*render_distance * 16) as f32,
                            (*distant_terrain * 16) as f32,
                        );
                    }

                    self.gpu_stamp(&encoder, frame, "distant");

                    let anchor = self.camera.anchor();

                    if !destroy_info.is_empty() {
                        self.block_overlay_pipeline.draw_all(
                            &mut pass,
                            frame,
                            *block_render,
                            destroy_info,
                            anchor,
                        );
                    }
                    let ent_frustum = self.camera.frustum_planes();
                    let ent_cull_dist = entity_cull_distance(*render_distance);

                    self.entity_shadow_pipeline
                        .draw(&mut pass, frame, shadows, anchor, eye);

                    self.entity_renderer.draw(
                        &mut pass,
                        frame,
                        entities,
                        &ent_frustum,
                        anchor,
                        eye,
                        ent_cull_dist,
                        DrawTarget::Camera,
                    );

                    self.block_entity_pipeline.draw(
                        &self.ctx.device,
                        &mut pass,
                        frame,
                        anchor,
                        block_entities.camera(),
                    );

                    self.item_entity_pipeline.draw(
                        &self.ctx.device,
                        &mut pass,
                        frame,
                        item_entities,
                    );

                    self.custom_geometry_pipeline.draw(&mut pass, frame);
                    self.map_pipeline.draw_world(&mut pass, frame);

                    // Break particles draw after entities but before
                    // translucent water: they write depth, and pomme's water
                    // doesn't, so this lets water blend over particles behind
                    // it (vanilla draws particles after all translucents into a
                    // depth-sharing target).
                    self.particle_pipeline.draw(&mut pass, frame);

                    // After entities, block entities and particles, as
                    // `LevelRenderer.submitFeatures` submits it.
                    // Eternal: a pack's core lines shader may hide the outline
                    // of the block the camera is inside (MineTanki's camera
                    // blocks); vanilla draws it.
                    let hidden = block_outline.as_ref().is_some_and(|(origin, _)| {
                        self.core_lines_hide_camera_block && {
                            let eye = self.camera.eye_from_anchor() - (*origin - anchor).as_vec3();
                            eye.cmpge(glam::Vec3::splat(-0.001)).all()
                                && eye.cmple(glam::Vec3::splat(1.001)).all()
                        }
                    });
                    if let Some((origin, boxes)) = block_outline.as_ref().filter(|_| !hidden) {
                        let origin = (*origin - anchor).as_vec3();
                        // Eternal: in the world's image's pixels.
                        let screen = [
                            self.swapchain.extent.width as f32,
                            self.swapchain.extent.height as f32,
                        ];
                        self.block_outline_pipeline
                            .draw(&mut pass, frame, boxes, origin, screen);
                    }

                    self.gpu_stamp(&encoder, frame, "entities");

                    self.entity_renderer.draw_water_masks(&mut pass, frame);

                    // Translucent terrain draws after opaque terrain and
                    // entities so it blends over them; depth-tested (occluded
                    // by geometry in front) but doesn't write depth.
                    // TODO: vanilla writes depth here and sorts its translucent
                    // quads back to front.
                    {
                        let device = &self.ctx.device;
                        let chunk_pipeline = &mut self.chunk_pipeline;
                        chunk_pipeline.bind_translucent(&mut pass, frame);
                        self.chunk_buffers.draw_indirect_with(
                            &pass,
                            frame,
                            Layer::Translucent,
                            View::Camera,
                            &mut |id, quads| chunk_pipeline.bind_quads(device, &pass, id, quads),
                        );
                        self.moving_block_buffers.draw(
                            &pass,
                            frame,
                            Layer::Translucent,
                            &mut |id, quads| chunk_pipeline.bind_quads(device, &pass, id, quads),
                        );
                    }
                    self.gpu_stamp(&encoder, frame, "translucent");

                    // Clouds draw after opaque world geometry (so terrain
                    // occludes them) and before weather, depth-tested against
                    // the scene.
                    if !*eyes_in_water {
                        self.cloud_pipeline.update_and_draw(
                            &mut pass,
                            frame,
                            &self.camera,
                            sky,
                            *cloud_mode,
                        );
                    }

                    // Weather draws after opaque world geometry (depth-tested
                    // against terrain) but before the depth clear for the hand
                    // pass.
                    self.weather_pipeline.update_and_draw(
                        &mut pass,
                        frame,
                        &self.camera,
                        sky,
                        weather,
                    );

                    if *show_chunk_borders {
                        self.chunk_border_pipeline.draw(&mut pass, frame);
                    }
                    self.hitbox_pipeline.draw(&mut pass, frame);
                    self.world_text_pipeline.draw(&mut pass, frame);
                    // Last in the pass, as in vanilla: the walls write depth,
                    // which would cut off anything drawn behind them after.
                    self.world_border_pipeline.update_and_draw(
                        &mut pass,
                        frame,
                        &self.camera,
                        world_border,
                        *render_distance as f32 * 16.0,
                    );
                    self.gpu_stamp(&encoder, frame, "clouds");
                    cull_ms
                };

                pass.clear_depth(scissor);

                if *render_first_person_hand
                    && self.camera.mode == camera::CameraMode::FirstPerson
                    && self.camera.top_down().is_none()
                {
                    let aspect = sw / sh.max(1.0);
                    let hud_fov = self.camera.hud_fov_radians();
                    // Vanilla applies bobHurt (death + hurt) and bobView to the
                    // first-person arm/item pose stack as well as the world.
                    let view_effect = self.camera.view_effect_matrix();
                    let hand_pose = self.camera.hand_pose();
                    // Vanilla submitArmWithItem draws the bare arm only for an
                    // empty main hand; held items render alone, and an empty
                    // offhand draws nothing. The main arm is the options' one,
                    // which the server echoes back as `getMainArm`.
                    // TODO: the crossbow loading pose, once crossbow use is
                    // tracked.
                    // `FirstPersonHandsAndItemsRenderer`: the sleeve of the
                    // arm drawn.
                    let sleeve = |right: bool| {
                        if right {
                            PlayerModelPart::RightSleeve
                        } else {
                            PlayerModelPart::LeftSleeve
                        }
                        .shown_in(self.skin_parts)
                    };
                    let mut arms = Vec::new();
                    if shown_hands.main && !hands_held[0] {
                        arms.push(pipelines::hand::ArmDraw {
                            model: pipelines::hand::player_arm_model(
                                swing_progress[0],
                                // Eternal: the hand's height.
                                self.inverse_arm_heights[0],
                                *main_hand_right,
                            ),
                            right_arm: *main_hand_right,
                            sleeve: sleeve(*main_hand_right),
                        });
                    }
                    // Eternal: the arms holding a map.
                    arms.extend(
                        self.held_map_arms
                            .iter()
                            .map(|arm| pipelines::hand::ArmDraw {
                                model: arm.model,
                                right_arm: arm.right_arm,
                                sleeve: sleeve(arm.right_arm),
                            }),
                    );
                    self.hand_pipeline.draw_arms(
                        &mut pass,
                        frame,
                        aspect,
                        hud_fov,
                        &arms,
                        view_effect,
                        hand_pose,
                        *hand_light,
                        sky.cardinal_light,
                    );
                    // Eternal: a held map's background and picture.
                    self.map_pipeline.draw_hand(&mut pass, frame);
                    let shown = [shown_hands.main, shown_hands.off];
                    let hands: Vec<_> = (0..2)
                        .filter(|&i| shown[i])
                        // Eternal: a map draws as a map, not its item.
                        .filter(|&i| held_maps[i].is_none())
                        .filter_map(|i| {
                            Some(HeldHand {
                                item: held_items[i].as_ref()?,
                                main_hand: i == 0,
                                right_arm: *main_hand_right == (i == 0),
                                swing_progress: swing_progress[i],
                                use_anim: use_anim[i],
                                // Eternal: the hand's height.
                                inverse_arm_height: self.inverse_arm_heights[i],
                            })
                        })
                        .collect();
                    if !hands.is_empty() {
                        self.held_item_pipeline.update_and_draw(
                            &self.ctx.device,
                            &mut pass,
                            frame,
                            aspect,
                            hud_fov,
                            &hands,
                            &self.item_entity_pipeline,
                            view_effect,
                            hand_pose,
                            *hand_light,
                            sky.cardinal_light,
                        );
                    }
                }

                self.gpu_stamp(&encoder, frame, "hand");

                // Eternal: Render Scale. The world is done: laid over the
                // window's image, the rest draws at the window's size.
                if scaled {
                    let world = self.swapchain.extent;
                    pass.end();
                    self.swapchain.scaled_to_sampled(&encoder);
                    self.swapchain.leave_scaled();
                    let window = self.swapchain.extent;
                    pass = encoder.begin_render_pass(
                        &self.ctx.device,
                        &self
                            .swapchain
                            .pass(image_index, rhi::LoadOp::Clear(clear_color)),
                    );
                    self.world_scaler
                        .draw(&mut pass, window, world, self.upscale_sharpening);
                    sw = window.width as f32;
                    sh = window.height as f32;
                    scissor = rhi::Rect::covering(window);
                    self.gpu_stamp(&encoder, frame, "upscale");
                }

                // Vanilla blits the outline after the hand, before the GUI.
                if self.entity_renderer.has_outlines() || self.item_entity_pipeline.has_outlines() {
                    pass.end();
                    let mut outline = self.entity_outline.begin(&self.ctx.device, &encoder);
                    self.entity_renderer.draw_outlines(&mut outline, frame);
                    self.item_entity_pipeline.draw_outlines(&mut outline, frame);
                    self.entity_outline
                        .finish(&self.ctx.device, &encoder, outline);
                    pass = self.resume_frame_pass(&encoder, image_index);
                    self.entity_outline.composite(&mut pass);
                }

                // Vanilla `applyPostEffects`, straight after the outline.
                if self.post_effects.effect().is_some() {
                    pass.end();
                    self.post_effects.apply(
                        &self.ctx.device,
                        &encoder,
                        self.swapchain.image(image_index),
                    );
                    pass = self.resume_frame_pass(&encoder, image_index);
                    self.post_effects.finish(&mut pass);
                }

                self.gpu_stamp(&encoder, frame, "post");

                if portal {
                    self.custom_geometry_pipeline.draw_screen_portal(&mut pass);
                }
                let (blurred_pass, vbase) =
                    self.draw_until_blur(&encoder, image_index, frame, pass, pre_blur);
                pass = blurred_pass;
                let vbase = self.menu_pipeline.draw_prepared(
                    &self.ctx.device,
                    &mut pass,
                    frame,
                    sw,
                    sh,
                    below,
                    vbase,
                );

                // Each preview box gets its depth cleared and its own scissor
                // while the 3D content draws.
                if let Some(p) = player_preview
                    && let Some(rect) = preview_box_rect(p.rect, self.swapchain.extent)
                {
                    pass.clear_depth(rect);
                    pass.set_scissor_rect(rect);
                    // Hands are main then off; arms are right then left.
                    let arm_hand = |arm: usize| usize::from(*main_hand_right != (arm == 0));
                    let arm_poses = [0, 1].map(|arm| {
                        let hand = arm_hand(arm);
                        HumanoidArmPose::for_hand(
                            hands_held[hand],
                            matches!(use_anim[hand], Some(UseAnim::Block)),
                        )
                    });
                    let preview = self.skin_preview.draw_in_box(
                        &mut pass,
                        frame,
                        p,
                        sw,
                        sh,
                        &self.entity_renderer,
                        arm_poses,
                    );
                    let hands: Vec<_> = (0..2)
                        .filter_map(|arm| {
                            let hand = arm_hand(arm);
                            Some(PreviewHand {
                                item: preview_items.as_ref()?[hand].as_ref()?,
                                right_arm: arm == 0,
                                hand: preview.hands[arm],
                            })
                        })
                        .collect();
                    if !hands.is_empty() {
                        self.held_item_pipeline.draw_preview(
                            &self.ctx.device,
                            &mut pass,
                            frame,
                            preview.view_proj,
                            preview.normal_basis,
                            &hands,
                            &self.item_entity_pipeline,
                        );
                    }
                    pass.set_scissor_rect(scissor);
                }

                if let Some(p) = book_preview
                    && let Some(rect) = preview_box_rect(p.rect, self.swapchain.extent)
                {
                    pass.clear_depth(rect);
                    pass.set_scissor_rect(rect);
                    self.book_preview.draw_in_box(&mut pass, frame, *p, sw, sh);
                    pass.set_scissor_rect(scissor);
                }

                if let Some(draw) = entity_preview
                    && let Some(rect) = preview_box_rect(draw.preview.rect, self.swapchain.extent)
                {
                    pass.clear_depth(rect);
                    pass.set_scissor_rect(rect);
                    let view_proj = gui_view_proj(sw, sh);
                    self.entity_renderer.draw_in_gui(
                        &mut pass,
                        frame,
                        &draw.preview.info,
                        view_proj,
                    );
                    let hands: Vec<_> = draw
                        .hands
                        .iter()
                        .map(|(item, right_arm, hand)| PreviewHand {
                            item,
                            right_arm: *right_arm,
                            hand: *hand,
                        })
                        .collect();
                    if !hands.is_empty() {
                        // Already in the box's view space, where its items
                        // are lit.
                        self.held_item_pipeline.draw_preview(
                            &self.ctx.device,
                            &mut pass,
                            frame,
                            view_proj,
                            glam::Mat3::IDENTITY,
                            &hands,
                            &self.item_entity_pipeline,
                        );
                    }
                    pass.set_scissor_rect(scissor);
                }

                self.menu_pipeline.draw_prepared(
                    &self.ctx.device,
                    &mut pass,
                    frame,
                    sw,
                    sh,
                    above,
                    vbase,
                );

                self.last_timings.cull_ms = cull_ms;
                self.last_timings.frame_ms = frame_start.elapsed().as_secs_f32() * 1000.0;
            }
            RenderMode::MainMenu {
                scroll,
                elements: _,
                cursor,
                skin,
            } => {
                let aspect = sw / sh.max(1.0);
                self.panorama_pipeline
                    .draw(&mut pass, frame, *scroll, aspect, 0.0);

                let (blurred_pass, vbase) =
                    self.draw_until_blur(&encoder, image_index, frame, pass, pre_blur);
                pass = blurred_pass;

                if let Some(skin) = *skin {
                    self.skin_preview.draw(
                        &mut pass, frame, aspect, skin.at.0, skin.at.1, skin.scale, cursor.0,
                        cursor.1, sw, sh,
                    );
                }

                let vbase = self.menu_pipeline.draw_prepared(
                    &self.ctx.device,
                    &mut pass,
                    frame,
                    sw,
                    sh,
                    below,
                    vbase,
                );
                self.menu_pipeline.draw_prepared(
                    &self.ctx.device,
                    &mut pass,
                    frame,
                    sw,
                    sh,
                    above,
                    vbase,
                );
            }
        }

        pass.end();
        self.swapchain.ready_to_present(&encoder, image_index);
        self.gpu_stamp(&encoder, frame, "hud");

        // The image is ready to present; grab it first if F2 was pressed.
        self.screenshot.record_if_armed(
            &self.ctx.device,
            &encoder,
            frame,
            self.swapchain.image(image_index),
            self.swapchain.presented_use(),
            self.swapchain.extent,
            self.swapchain.is_bgra(),
        );

        self.gui_item_atlas.end_frame();

        let t_present = std::time::Instant::now();
        let presented =
            self.frames
                .submit_and_present(encoder, &self.ctx, &self.swapchain, image_index)?;
        self.retired.submitted();
        if let Some(timer) = &mut self.gpu_timer {
            timer.submitted(frame);
        }
        // Eternal: the 4K screenshot frame is on its way; back to the window.
        self.end_big_screenshot();
        match presented {
            rhi::Presented::Done => {}
            rhi::Presented::OutOfDate => self.swapchain_dirty = true,
            rhi::Presented::Suboptimal => {
                self.swapchain_dirty |= self.swapchain.surface_resized(&self.ctx)
            }
        }
        let present_ms = t_present.elapsed().as_secs_f32() * 1000.0;
        self.last_timings.fence_ms = fence_ms;
        self.last_timings.acquire_ms = acquire_ms;
        self.last_timings.present_ms = present_ms;
        Ok(())
    }
}

fn build_gui_item_atlas(
    device: &rhi::backend::Device,
    menu: &mut pipelines::menu_overlay::MenuOverlayPipeline,
    slot_px: u32,
) -> pipelines::gui_item_atlas::GuiItemAtlas {
    let atlas = pipelines::gui_item_atlas::GuiItemAtlas::new(device, slot_px);
    menu.set_item_atlas(device, atlas.color_texture(), atlas.sampler());
    atlas
}

fn warm_item_meshes(
    device: &rhi::backend::Device,
    item_entity_pipeline: &mut ItemEntityPipeline,
    uv_map: &chunk::atlas::AtlasUVMap,
    render_assets: &BlockRenderAssets,
) {
    if let Some(model) = render_assets.get_item_model("player_head") {
        item_entity_pipeline.ensure_skin_mesh(
            device,
            pipelines::gui_item::PLAYER_HEAD_SKIN_MESH,
            &model,
        );
    }
    // A pack's own namespaces build on first draw.
    for name in render_assets
        .item_names()
        .filter(|name| !name.contains(':'))
    {
        if let Some(model) = render_assets.get_item_model(name) {
            item_entity_pipeline.ensure_mesh(device, name, &model, uv_map);
        } else {
            item_entity_pipeline.ensure_flat_mesh(
                device,
                name,
                &render_assets.flat_item_layers(name),
                uv_map,
            );
        }
    }
}

/// Eternal: the items `CustomHeadLayer` draws as skulls (`AbstractSkullBlock`
/// items).
fn is_skull(kind: pomme_registry::builtin::ItemKind) -> bool {
    matches!(
        crate::player::inventory::item_resource_name(kind).as_str(),
        "skeleton_skull"
            | "wither_skeleton_skull"
            | "zombie_head"
            | "player_head"
            | "creeper_head"
            | "dragon_head"
            | "piglin_head"
    )
}

/// The GUI item name a player head with an uploaded skin bakes under,
/// followed by its head key.
const HEAD_SKIN_ITEM_PREFIX: &str = "player_head#skin:";

impl Drop for Renderer {
    fn drop(&mut self) {
        self.ctx.device.wait_idle();
        self.retired.destroy_all(&self.ctx.device);

        self.screenshot.destroy(&self.ctx.device);
        if let Some((_, Some(mut pack))) = self.shader_pack.take() {
            pack.destroy(&self.ctx.device);
        }
        self.chunk_buffers.destroy(&self.ctx.device);
        self.chunk_pipeline.destroy(&self.ctx.device);
        self.destroy_distant();
        self.lightmap.destroy(&self.ctx.device);
        self.hand_pipeline.destroy(&self.ctx.device);
        self.block_overlay_pipeline.destroy(&self.ctx.device);
        self.block_outline_pipeline.destroy(&self.ctx.device);
        self.sky_pipeline.destroy(&self.ctx.device);
        self.panorama_pipeline.destroy(&self.ctx.device);
        self.menu_pipeline.destroy(&self.ctx.device);

        self.entity_outline.destroy(&self.ctx.device);
        self.world_scaler.destroy(&self.ctx.device);
        self.post_effects.destroy(&self.ctx.device);
        self.skin_preview.destroy(&self.ctx.device);
        self.book_preview.destroy(&self.ctx.device);
        self.entity_renderer.destroy(&self.ctx.device);
        self.entity_shadow_pipeline.destroy(&self.ctx.device);
        self.moving_block_buffers.destroy(&self.ctx.device);
        self.block_entity_pipeline.destroy(&self.ctx.device);
        self.chunk_border_pipeline.destroy(&self.ctx.device);
        self.hitbox_pipeline.destroy(&self.ctx.device);
        self.item_entity_pipeline.destroy(&self.ctx.device);
        self.held_item_pipeline.destroy(&self.ctx.device);
        if let Some(glint) = self.glint_texture.take() {
            glint.destroy(&self.ctx.device);
        }
        self.weather_pipeline.destroy(&self.ctx.device);
        self.world_border_pipeline.destroy(&self.ctx.device);
        self.custom_geometry_pipeline.destroy(&self.ctx.device);
        self.map_pipeline.destroy(&self.ctx.device);
        self.particle_pipeline.destroy(&self.ctx.device);
        self.world_text_pipeline.destroy(&self.ctx.device);
        self.cloud_pipeline.destroy(&self.ctx.device);
        self.gui_item_pipeline.destroy(&self.ctx.device);
        self.gui_item_atlas.destroy(&self.ctx.device);
        self.atlas.destroy(&self.ctx.device);

        if let Some(timer) = &mut self.gpu_timer {
            timer.destroy(&self.ctx.device);
        }
        self.frames.destroy(&self.ctx.device);

        self.swapchain.destroy(&self.ctx);
    }
}

/// Entities aren't sent beyond the server's tracking range; a generous
/// render-distance cap just trims anything stray.
fn entity_cull_distance(render_distance: u32) -> f32 {
    // Eternal: scaled by Entity Distance.
    ((render_distance * 16) as f32 + 16.0) * view_options::entity_distance()
}

#[cfg(test)]
mod gui_view_proj_tests {
    #[test]
    fn the_gui_box_maps_pixels_to_clip_space_with_the_viewer_nearest() {
        let view_proj = super::gui_view_proj(800.0, 600.0);
        let clip = |x, y, z| view_proj.project_point3(glam::Vec3::new(x, y, z));
        assert_eq!(clip(0.0, 0.0, 0.0), glam::Vec3::new(-1.0, -1.0, 0.5));
        assert_eq!(clip(800.0, 600.0, 0.0), glam::Vec3::new(1.0, 1.0, 0.5));
        // Toward the viewer (+z) is nearer: a smaller depth.
        assert_eq!(clip(400.0, 300.0, 1000.0).z, 0.0);
        assert_eq!(clip(400.0, 300.0, -1000.0).z, 1.0);
    }
}

/// Eternal: GUI icons' item model and tints by what decides them (the item,
/// its stack, the holder and the team colour), kept while the render assets
/// are the same ones. Without it every icon on screen walks its item model
/// tree and builds its tint palette every frame.
mod gui_icon_cache {
    use std::collections::HashMap;
    use std::hash::{Hash, Hasher};

    use pomme_item::ItemStackData;

    use crate::world::block::item_model::ItemHolder;
    use crate::world::block::render_assets::BlockRenderAssets;

    /// Entries past which the cache starts over, as a long session sees
    /// many stacks once.
    const MAX_ENTRIES: usize = 4096;

    struct Entry {
        name: String,
        stack: Option<ItemStackData>,
        holder: Option<ItemHolder>,
        team: Option<u32>,
        resolved: Option<(String, Vec<u32>)>,
    }

    #[derive(Default)]
    struct Cache {
        assets: usize,
        len: usize,
        entries: HashMap<u64, Vec<Entry>>,
    }

    thread_local! {
        static CACHE: std::cell::RefCell<Cache> = Default::default();
    }

    /// The model and tints for an icon, from `resolve` the first time.
    pub fn resolve(
        assets: &BlockRenderAssets,
        name: &str,
        stack: Option<&ItemStackData>,
        holder: Option<ItemHolder>,
        team: Option<u32>,
        resolve: impl FnOnce() -> Option<(String, Vec<u32>)>,
    ) -> Option<(String, Vec<u32>)> {
        let address = std::ptr::from_ref(assets) as usize;
        let mut hasher = std::hash::DefaultHasher::new();
        (name, stack, holder, team).hash(&mut hasher);
        let key = hasher.finish();
        let matches = |e: &Entry| {
            e.name == name && e.stack.as_ref() == stack && e.holder == holder && e.team == team
        };
        let hit = CACHE.with_borrow_mut(|cache| {
            if cache.assets != address || cache.len >= MAX_ENTRIES {
                *cache = Cache {
                    assets: address,
                    ..Default::default()
                };
            }
            cache
                .entries
                .get(&key)
                .and_then(|bucket| bucket.iter().find(|e| matches(e)))
                .map(|e| e.resolved.clone())
        });
        if let Some(resolved) = hit {
            return resolved;
        }
        let resolved = resolve();
        CACHE.with_borrow_mut(|cache| {
            cache.len += 1;
            cache.entries.entry(key).or_default().push(Entry {
                name: name.to_owned(),
                stack: stack.cloned(),
                holder,
                team,
                resolved: resolved.clone(),
            });
        });
        resolved
    }
}

/// Eternal: the block outline to draw, at its anchor-relative origin: none
/// while the camera is inside the block and a pack's `rendertype_lines`
/// asks for that (MineTanki's core shader does).
fn shown_outline(
    camera: &camera::Camera,
    hide_camera_block: bool,
    block_outline: Option<(glam::DVec3, &'static [LocalBox])>,
) -> Option<(glam::Vec3, &'static [LocalBox])> {
    let (origin, boxes) = block_outline?;
    let origin = (origin - camera.anchor()).as_vec3();
    let eye = camera.eye_from_anchor() - origin;
    let inside =
        eye.cmpge(glam::Vec3::splat(-0.001)).all() && eye.cmple(glam::Vec3::splat(1.001)).all();
    (!(hide_camera_block && inside)).then_some((origin, boxes))
}

/// Eternal: what a shader pack's distant programs draw with: the buffers,
/// and the camera's 32-block section and place in it, as the distant
/// pipeline's scene uniform has them.
fn pack_distant_draw(
    buffers: &distant::gpu::DistantBuffers,
    eye: glam::DVec3,
) -> pipelines::shaderpack::PackDistantDraw<'_> {
    let section = (eye / 32.0).floor();
    pipelines::shaderpack::PackDistantDraw {
        inputs: buffers.pack_inputs(),
        camera_section: section.as_ivec3(),
        sub_pos: (eye - section * 32.0).as_vec3(),
    }
}
