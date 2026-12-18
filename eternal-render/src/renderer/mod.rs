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
// Eternal: non-temporal stores into the frame's mapped buffers.
pub(crate) mod stream_store;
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

// Eternal: 2 was measured and lost 1% lows; see docs/eternal/rendering.md,
// "Frames in flight".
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
use chunk::occlusion_graph::ChunkMasks;
use eternal_core::components::{LookDirection, Position};
use eternal_game::player::skin::{SkinData, fetch_skin_texture};
use eternal_game::world::block::item_model::{DisplayContext, ItemContext, ItemHolder, ItemUse};
use eternal_game::world::block::render_assets::{
    BlockRenderAssets, BlockRenderView, LoadProgress, LoadStage,
};
use eternal_models::entity_model::{HumanoidArmPose, PlayerModelPart};
use eternal_resources::ResourceManager;
use eternal_terrain::chunk::block_lighter::LightLevels;
use eternal_text::font::{FontOptions, FontSources};
use eternal_world::block_shape::LocalBox;
use eternal_world::position::{BlockPos, ChunkPos};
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
use pipelines::world_text::WorldTextPipeline;
use pomme_block::BlockState;
use thiserror::Error;
use winit::dpi::PhysicalSize;
use winit::window::Window;

use crate::renderer::pipelines::chunk_borders::ChunkBorderPipeline;
use crate::renderer::pipelines::held_item::{HandRenderSelection, HeldHand, PreviewHand, UseAnim};
use crate::renderer::pipelines::item_entity::ItemEntityPipeline;

mod frame_begin;
#[allow(unused_imports)]
pub use frame_begin::*;
mod setters;
#[allow(unused_imports)]
pub use setters::*;
mod pack_world;
#[allow(unused_imports)]
pub use pack_world::*;
mod camera_view;
#[allow(unused_imports)]
pub use camera_view::*;
mod queries;
#[allow(unused_imports)]
pub use queries::*;
mod assets;
#[allow(unused_imports)]
pub use assets::*;
mod skins_items;
#[allow(unused_imports)]
pub use skins_items::*;
mod render_frame;
#[allow(unused_imports)]
pub use render_frame::*;

/// CPU data prepared against a candidate view before it is published, so the
/// GPU half of a reload has nothing left that can fail.
pub struct PreparedResources {
    menu_fonts: PreparedFontAtlas,
    render_assets: BlockRenderAssets,
    model_inputs: eternal_game::world::block::model::ModelInputs,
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
        world_border: &'a eternal_game::world::border::BorderRenderState,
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
    map_quads: Vec<pipelines::map::FramedMap>,
    /// Eternal: last frame's framed maps, emptied, for the next to fill.
    map_quads_spare: Vec<pipelines::map::FramedMap>,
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
        Arc<eternal_shaderpack::ShaderPack>,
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
    /// Eternal: what the last resource reload had to give up (its textures
    /// not fitting in video memory), for the game to tell the player once.
    resource_warning: Option<String>,
    /// What the selected pack reads about the player's surroundings.
    pack_world: pipelines::shaderpack::PackWorld,
    chunk_buffers: ChunkBufferStore,
    distant: Option<Distant>,
    /// Each drawn column's compiled sections and bottom section, and what the
    /// occlusion graph last showed: the bounds distant terrain starts from
    /// when it turns on.
    distant_columns: HashMap<ChunkPos, (u32, i32)>,
    chunk_visibility: Arc<ChunkMasks>,
    frames: rhi::backend::Frames,
    gpu_timer: Option<rhi::backend::GpuTimer>,
    screenshot: screenshot::ScreenshotCapture,
    swapchain_dirty: bool,
    /// Eternal: minimised with the GPU idle; see `render_frame`.
    minimized_idle: bool,
    /// The native window is gone (Android backgrounded the app), and with it
    /// the surface and swapchain; nothing renders until `resume`.
    suspended: bool,
    vsync: eternal_rhi::vsync_mode::VsyncMode,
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
    /// Eternal: skins, heads, maps and the face atlas made during play,
    /// uploaded on the next frame's command buffer instead of a submit that
    /// waits for the GPU.
    texture_uploads: util::TextureUploads,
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
    model_inputs: Arc<eternal_game::world::block::model::ModelInputs>,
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
    use pomme_registry::builtin::ItemKind;
    // By kind, not by a name built for each test.
    matches!(
        kind,
        ItemKind::SkeletonSkull
            | ItemKind::WitherSkeletonSkull
            | ItemKind::ZombieHead
            | ItemKind::PlayerHead
            | ItemKind::CreeperHead
            | ItemKind::DragonHead
            | ItemKind::PiglinHead
    )
}

/// The GUI item name a player head with an uploaded skin bakes under,
/// followed by its head key.
const HEAD_SKIN_ITEM_PREFIX: &str = "player_head#skin:";

impl Drop for Renderer {
    fn drop(&mut self) {
        self.ctx.device.wait_idle();
        self.retired.destroy_all(&self.ctx.device);
        self.texture_uploads.destroy(&self.ctx.device);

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

    use eternal_game::world::block::item_model::ItemHolder;
    use eternal_game::world::block::render_assets::BlockRenderAssets;
    use pomme_item::ItemStackData;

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
