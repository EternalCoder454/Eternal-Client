//! A loaded shader pack's render path, Iris's pipeline in milestone 1: the
//! `shadow` program draws terrain into the shadow maps from the sun or moon,
//! the `gbuffers_*` programs draw the sky, terrain, entities, block entities
//! and particles into the pack's `colortex` targets, with `prepare*` passes
//! before them and `deferred*` and `composite*` passes over them, and `final`
//! writes the swapchain.

use std::collections::BTreeMap;
use std::sync::Arc;

use eternal_models::entity_model::EntityVertex;
use eternal_shaderpack::alpha_test::AlphaTest;
use eternal_shaderpack::compute::CompiledCompute;
use eternal_shaderpack::directives::{
    BufferSettings, ShadowSettings, TargetSettings, buffer_index, shadow_buffer_index,
};
use eternal_shaderpack::expr::Value;
use eternal_shaderpack::glsl::translate::{SamplerKind, Translated, UniformType};
use eternal_shaderpack::prelude::Geometry;
use eternal_shaderpack::programs::{Gbuffers, Stage};
use eternal_shaderpack::uniforms::CustomUniforms;
use eternal_terrain::chunk::atlas::TextureAtlas;
use eternal_terrain::chunk::buffer::CHUNK_VERTEX_BUFFERS;
use glam::{DVec3, IVec2, IVec3, Mat4, Vec3, Vec4};

use crate::renderer::pipelines::entity_renderer::{PackShadow, SWIRL_BLEND};
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::pipelines::particle::ParticleVertex;
use crate::renderer::pipelines::sky::{
    SKY_PUSH_SIZE, SkyDraw, SkyPipeline, SkyVertex, celestial_pose,
};
use crate::renderer::rhi::{self, TextureTransition, TextureUse};
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, util};
use crate::shaderpack::{self, CompiledProgram, PackError, ProgramText, ShaderPack};

/// Buffers a pack can name, `colortex0` to `colortex31`.
const BUFFERS: usize = 32;

/// What the geometry passes draw, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PackGeometry {
    /// The `shadow` program over solid and cutout terrain.
    ShadowTerrain,
    /// `shadow_entities`, or `shadow`, over entities.
    ShadowEntities,
    /// `shadow_block`, or `shadow`, over block entities.
    ShadowBlockEntities,
    /// The `shadow` program over translucent terrain.
    ShadowWater,
    SkyBasic,
    SkyTextured,
    Terrain,
    Entities,
    /// Translucent entity layers: slime shells, seen-invisible mobs.
    EntitiesTranslucent,
    /// Emissive eye layers.
    EntityEyes,
    BlockEntities,
    /// Opaque and cutout particles.
    Particles,
    Water,
    /// Translucent particles, after water.
    ParticlesTranslucent,
    /// Eternal: rain and snow (`gbuffers_weather`), after translucents.
    Weather,
    /// Eternal: dropped and thrown items on the cutout sheet, through
    /// `gbuffers_entities` as Iris draws them.
    Items,
    /// Eternal: the block-break cracks (`gbuffers_damagedblock`).
    DamagedBlock,
    /// Eternal: the block outline, chunk borders and hitboxes
    /// (`gbuffers_line`, else `gbuffers_basic`), after translucents.
    Lines,
    /// Eternal: vanilla's clouds (`gbuffers_clouds`, else
    /// `gbuffers_textured`), after translucents, when the pack keeps them.
    Clouds,
    /// Eternal: name tags' see-through layer and the world text tested
    /// against depth, through `gbuffers_entities_translucent` (else
    /// `gbuffers_entities`) after translucents, as Iris draws text.
    TextSeeThrough,
    Text,
    /// Eternal: distant terrain's opaque sections (`dh_terrain`), after
    /// opaque terrain, into the pack's own distant depth (`dhDepthTex`).
    Distant,
    /// Eternal: distant terrain's translucent sections (`dh_water`, else
    /// `dh_terrain`), with the water.
    DistantWater,
}

/// Eternal: what distant terrain draws through a pack with: its buffers,
/// the camera's 32-block section and its place in it, and its projection
/// (`dhProjection`).
pub struct PackDistantDraw<'a> {
    pub inputs: eternal_terrain::distant::gpu::DistantPackInputs<'a>,
    pub camera_section: glam::IVec3,
    pub sub_pos: Vec3,
}

/// Eternal: distant terrain's projection and reach, for the `dh*`
/// uniforms.
#[derive(Clone, Copy)]
pub struct PackDistant {
    /// `dhProjection`, in OpenGL's clip conventions.
    pub projection: Mat4,
    pub near: f32,
    pub far: f32,
    /// `dhRenderDistance`, in blocks.
    pub render_distance: f32,
}

/// Eternal: the push constants of [`PackGeometry::Distant`]: the projection,
/// the camera's section and its place in it (`DISTANT_PUSH` in the
/// prelude).
const DISTANT_PUSH_SIZE: u32 = 96;

/// Eternal: a new identity for each pack depth texture ([`FrameDepth::key`]).
fn next_depth_key() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Eternal: whether `ETERNAL_PACK_STAMPS` asks for a GPU stamp after each
/// pack pass (a diagnostic: the frame_times line names every pass).
pub fn detail_stamps() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ETERNAL_PACK_STAMPS").is_some())
}

/// Eternal: a stamp name for a full-screen program, made once per program.
fn program_stamp_label(stage: Stage, index: usize) -> &'static str {
    static NAMES: std::sync::Mutex<Vec<(Stage, usize, &'static str)>> =
        std::sync::Mutex::new(Vec::new());
    let mut names = NAMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, _, name)) = names.iter().find(|(s, i, _)| *s == stage && *i == index) {
        return name;
    }
    let name: &'static str = Box::leak(format!("pack {stage:?} #{index}").into_boxed_str());
    names.push((stage, index, name));
    name
}

impl PackGeometry {
    /// Eternal: its name in the frame_times line, with `ETERNAL_PACK_STAMPS`.
    fn stamp_label(self) -> &'static str {
        match self {
            Self::ShadowTerrain => "pack geo shadow terrain",
            Self::ShadowEntities => "pack geo shadow entities",
            Self::ShadowBlockEntities => "pack geo shadow block entities",
            Self::ShadowWater => "pack geo shadow water",
            Self::SkyBasic => "pack geo sky basic",
            Self::SkyTextured => "pack geo sky textured",
            Self::Terrain => "pack geo terrain",
            Self::Entities => "pack geo entities",
            Self::EntitiesTranslucent => "pack geo entities translucent",
            Self::EntityEyes => "pack geo eyes",
            Self::BlockEntities => "pack geo block entities",
            Self::Particles => "pack geo particles",
            Self::Water => "pack geo water",
            Self::ParticlesTranslucent => "pack geo particles translucent",
            Self::Weather => "pack geo weather",
            Self::Items => "pack geo items",
            Self::DamagedBlock => "pack geo damaged block",
            Self::Lines => "pack geo lines",
            Self::Clouds => "pack geo clouds",
            Self::TextSeeThrough => "pack geo text see-through",
            Self::Text => "pack geo text",
            Self::Distant => "pack geo distant",
            Self::DistantWater => "pack geo distant water",
        }
    }

    /// The geometry it draws: itself, or the one a shadow geometry casts.
    fn drawn(self) -> Self {
        match self {
            Self::ShadowTerrain => Self::Terrain,
            Self::ShadowEntities => Self::Entities,
            Self::ShadowBlockEntities => Self::BlockEntities,
            Self::ShadowWater => Self::Water,
            other => other,
        }
    }

    /// Whether it draws into the shadow maps.
    pub fn shadow(self) -> bool {
        self != self.drawn()
    }

    /// Whether it draws chunk sections, which read the sprite rectangles.
    fn terrain(self) -> bool {
        matches!(self.drawn(), Self::Terrain | Self::Water)
    }

    /// Eternal: whether it draws distant terrain.
    pub fn distant(self) -> bool {
        matches!(self, Self::Distant | Self::DistantWater)
    }

    /// Whether it draws the translucent water sections.
    fn water(self) -> bool {
        self.drawn() == Self::Water
    }

    /// Its `gbuffers_*` program, if it isn't a shadow one.
    fn gbuffers(self) -> Option<Gbuffers> {
        Some(match self {
            Self::ShadowTerrain
            | Self::ShadowEntities
            | Self::ShadowBlockEntities
            | Self::ShadowWater => return None,
            Self::SkyBasic => Gbuffers::SkyBasic,
            Self::SkyTextured => Gbuffers::SkyTextured,
            Self::Terrain => Gbuffers::Terrain,
            Self::Entities => Gbuffers::Entities,
            Self::EntitiesTranslucent => Gbuffers::EntitiesTrans,
            Self::EntityEyes => Gbuffers::SpiderEyes,
            Self::BlockEntities => Gbuffers::Block,
            Self::Particles => Gbuffers::Particles,
            Self::Water => Gbuffers::Water,
            Self::ParticlesTranslucent => Gbuffers::ParticlesTrans,
            Self::Weather => Gbuffers::Weather,
            Self::Items => Gbuffers::Entities,
            Self::DamagedBlock => Gbuffers::DamagedBlock,
            Self::Lines => Gbuffers::Line,
            Self::Clouds => Gbuffers::Clouds,
            Self::TextSeeThrough | Self::Text => Gbuffers::EntitiesTrans,
            Self::Distant => Gbuffers::DhTerrain,
            Self::DistantWater => Gbuffers::DhWater,
        })
    }

    /// Its program's source in `pack`'s `dimension`, `None` if it has none.
    fn source(self, pack: &ShaderPack, dimension: &str) -> Result<Option<ProgramText>, PackError> {
        if let Some(program) = self.gbuffers() {
            return pack.gbuffers(dimension, program);
        }
        let own = match self {
            Self::ShadowEntities => pack.program(dimension, "shadow_entities")?,
            Self::ShadowBlockEntities => pack.program(dimension, "shadow_block")?,
            _ => None,
        };
        match own {
            Some(text) => Ok(Some(text)),
            None => pack.program(dimension, "shadow"),
        }
    }

    /// Iris's alpha test for the vanilla render type it draws (`ShaderKey`,
    /// with Sodium's terrain keys).
    fn alpha_test(self) -> AlphaTest {
        match self {
            // TODO: cutout terrain tests at half alpha
            // (`SODIUM_TERRAIN_CUTOUT`), once its draws are told apart, and so
            // does the sunrise fan (`SKY_BASIC_COLOR`, non-zero alpha), which
            // shares the sky's program.
            // Eternal: cutout terrain tests at half alpha, solid not at all.
            Self::ShadowTerrain | Self::Terrain => AlphaTest::TERRAIN_LAYER,
            Self::SkyBasic | Self::SkyTextured | Self::Distant | Self::DistantWater => {
                AlphaTest::OFF
            }
            Self::EntityEyes => AlphaTest::NON_ZERO,
            // `ENTITIES_CUTOUT`, most entities' render type.
            // TODO: `ENTITIES_SOLID` ones aren't tested.
            _ => AlphaTest::ONE_TENTH,
        }
    }

    /// The vertices it draws.
    fn vertices(self) -> Geometry {
        // Eternal: items read `gbuffers_entities` with their own vertices.
        if self == Self::Items {
            return Geometry::Item;
        }
        if matches!(self, Self::Text | Self::TextSeeThrough) {
            return Geometry::Text;
        }
        let program = self.drawn().gbuffers();
        shaderpack::gbuffers_geometry(program.expect("drawn geometry has a gbuffers program"))
    }
}

/// `ProgramId.SpiderEyes`'s default blend override: the eyes add their
/// color and keep the target's alpha.
const SPIDER_EYES_BLEND: rhi::BlendState = rhi::BlendState {
    color: rhi::BlendComponent {
        src: rhi::BlendFactor::SrcAlpha,
        dst: rhi::BlendFactor::One,
    },
    alpha: rhi::BlendComponent {
        src: rhi::BlendFactor::Zero,
        dst: rhi::BlendFactor::One,
    },
};

/// Which entities a pack's shadow pass draws: `shaders.properties`'s
/// `shadowEntities`, `shadowPlayer` and `shadowBlockEntities`, with Iris's
/// defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadowCasters {
    entities: bool,
    player: bool,
    block_entities: bool,
}

impl ShadowCasters {
    fn read(pack: &ShaderPack) -> Self {
        Self {
            entities: pack.property_bool("shadowEntities", true),
            player: pack.property_bool("shadowPlayer", false),
            // TODO: `shadowLightBlockEntities`, which keeps the light-emitting
            // ones with this off.
            block_entities: pack.property_bool("shadowBlockEntities", true),
        }
    }

    /// Whether an entity that is `role` to the pass casts a shadow.
    pub fn casts(self, role: PackShadow) -> bool {
        match role {
            PackShadow::Entity => self.entities,
            PackShadow::Player | PackShadow::FirstPersonPlayer => self.entities || self.player,
            PackShadow::Spectator => false,
        }
    }

    /// Whether the pass draws `geometry` at all.
    fn draws(self, geometry: PackGeometry) -> bool {
        match geometry {
            PackGeometry::ShadowEntities => self.casts(PackShadow::Player),
            PackGeometry::ShadowBlockEntities => self.block_entities,
            _ => true,
        }
    }
}

/// A geometry program's pipeline and the groups it binds at sets 0-2; the
/// caller binds the albedo texture at set 3.
#[derive(Clone, Copy)]
pub struct PackBinding {
    pub pipeline: rhi::backend::RenderPipeline,
    /// The program's second pipeline state, if it has one.
    pub variant: Option<rhi::backend::RenderPipeline>,
    /// Eternal: cutout terrain's depth pre-pass and its shading pass over
    /// that depth ([`Program::cutout`]).
    pub cutout: Option<(rhi::backend::RenderPipeline, rhi::backend::RenderPipeline)>,
    /// Eternal: the program fades chunks out by distance, so `variant` (the
    /// early-depth copy) draws only the near sections and `pipeline` the far
    /// ones (`eternal_terrain::chunk::buffer::Band`).
    pub fades: bool,
    pub sets: [rhi::backend::BindGroup; 3],
}

/// The world state a frame's uniforms are read from.
pub struct PackFrame {
    /// `gbufferModelView`: rotation and view bob, eye-relative.
    pub view: Mat4,
    /// `gbufferProjection`, in OpenGL's clip conventions.
    pub projection: Mat4,
    /// The eye, in world space.
    pub camera: DVec3,
    /// The eye relative to the render anchor, and the anchor.
    pub eye: Vec3,
    pub anchor: IVec3,
    pub day_time: u64,
    pub sun_angle_degrees: f32,
    pub moon_phase: u8,
    pub rain: f32,
    pub fog_color: Vec3,
    pub sky_color: Vec3,
    pub fog: [f32; 2],
    pub near: f32,
    pub far: f32,
    /// `eyeBrightness`: the eye's block and sky light, 0..240.
    pub eye_light: [f32; 2],
    /// `isEyeInWater`: 0 in air, 1 water, 2 lava, 3 powder snow.
    pub eye_in_water: i32,
    /// `nightVision` and `darknessFactor`.
    pub night_vision: f32,
    pub darkness: f32,
    pub screen_brightness: f32,
    /// The block atlas's width and height, in texels.
    pub atlas_size: [u32; 2],
    pub world: PackWorld,
    /// Eternal: `cloudHeight`, the cloud layer's altitude.
    pub cloud_height: f32,
    /// Eternal: distant terrain's projection and reach while it draws.
    pub distant: Option<PackDistant>,
}

/// The player's surroundings as Iris reports them, from the game state.
#[derive(Clone, Default)]
pub struct PackWorld {
    /// The biome's registry id at the feet.
    pub biome: i32,
    /// Every biome's name, by registry id, for the `BIOME_*` constants.
    pub biome_names: Arc<[String]>,
    /// `PPT_NONE`, `PPT_RAIN` or `PPT_SNOW` at the feet.
    pub precipitation: i32,
    pub temperature: f32,
    pub rainfall: f32,
    pub blindness: f32,
}

/// `PommeFrame` in the preludes.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FrameUniform {
    view: [f32; 16],
    projection: [f32; 16],
    eye: [f32; 4],
    anchor: [i32; 4],
    atlas_size: [f32; 4],
    fog: [f32; 4],
    fog_color: [f32; 4],
}

type SamplerBindings = Vec<(u32, rhi::backend::BindingResource)>;

/// The set in `sets` made for `bindings`, or one `create` makes and `sets`
/// keeps.
fn cached_set(
    sets: &mut Vec<(SamplerBindings, rhi::backend::BindGroup)>,
    bindings: SamplerBindings,
    create: impl FnOnce(&SamplerBindings) -> rhi::backend::BindGroup,
) -> rhi::backend::BindGroup {
    if let Some((_, set)) = sets.iter().find(|(b, _)| *b == bindings) {
        return *set;
    }
    let set = create(&bindings);
    sets.push((bindings, set));
    set
}

/// One compiled program on the GPU.
struct Program {
    pipeline: rhi::backend::RenderPipeline,
    /// A second pipeline state: the sky's additive one for the sun, moon and
    /// stars, `gbuffers_entities`'s additive one for the energy swirl, or
    /// `gbuffers_entities_translucent`'s back-face culled one for
    /// `entityTranslucentCull`.
    variant: Option<rhi::backend::RenderPipeline>,
    /// Eternal: `gbuffers_terrain`'s cutout pair. The first draws depth only
    /// (no colour written, so the driver drops the shading and keeps the
    /// alpha test); the second, with early depth tests and no depth write,
    /// then shades each visible leaf pixel once instead of every stacked
    /// layer of leaves.
    cutout: Option<(rhi::backend::RenderPipeline, rhi::backend::RenderPipeline)>,
    /// Eternal: [`PackBinding::fades`].
    fades: bool,
    layout: rhi::backend::PipelineLayout,
    uniform_layout: rhi::backend::BindGroupLayout,
    sampler_layout: rhi::backend::BindGroupLayout,
    uniform_buffers: Vec<rhi::backend::Buffer>,
    uniform_sets: Vec<rhi::backend::BindGroup>,
    /// A sampler set for each set of bindings the program has read, which
    /// the ping-pong buffers keep to a few. A set never changes once
    /// written, so every frame in flight shares it, and none is freed while
    /// a frame may still use it.
    sampler_sets: Vec<(SamplerBindings, rhi::backend::BindGroup)>,
    compiled: CompiledProgram,
    /// Eternal: [`UniformValues::block`]'s custom uniform slots.
    custom_slots: Option<Vec<Option<u32>>>,
    /// The colortex indices its outputs write, in output order.
    draw_buffers: Vec<u8>,
    /// Eternal: `scale.<program>`, for a full-screen program.
    scale: Option<[f32; 3]>,
    /// Eternal: the buffers it sets `MipmapEnabled` for, whose mips are
    /// made before it runs and which it samples through them.
    mipmapped: Vec<u8>,
}

impl Program {
    fn destroy_sampler_sets(&mut self, device: &rhi::backend::Device) {
        util::destroy_bind_groups(device, self.sampler_sets.drain(..).map(|(_, set)| set));
    }
}

/// Eternal: frames an arena's set may go unbound before it's freed, well
/// past the frames in flight.
const ARENA_SET_FRAMES: u32 = 16;

/// Eternal: one compiled compute program on the GPU.
struct ComputeProgram {
    pipeline: rhi::backend::ComputePipeline,
    layout: rhi::backend::PipelineLayout,
    uniform_layout: rhi::backend::BindGroupLayout,
    sampler_layout: rhi::backend::BindGroupLayout,
    uniform_buffers: Vec<rhi::backend::Buffer>,
    uniform_sets: Vec<rhi::backend::BindGroup>,
    sampler_sets: Vec<(SamplerBindings, rhi::backend::BindGroup)>,
    compiled: CompiledCompute,
    /// Eternal: [`UniformValues::block`]'s custom uniform slots.
    custom_slots: Option<Vec<Option<u32>>>,
}

/// Eternal: a program's name without its folder (`world0/deferred1` →
/// `deferred1`).
fn program_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Eternal: the names compute programs run under, besides the stages':
/// `setup` once, `begin` every frame and `shadowcomp` after the shadow
/// pass, each with its numbered followers.
fn compute_names() -> impl Iterator<Item = String> {
    ["setup", "begin", "shadowcomp"]
        .into_iter()
        .flat_map(|base| {
            std::iter::once(base.to_owned()).chain((1..100).map(move |i| format!("{base}{i}")))
        })
        .chain(Stage::ALL.into_iter().flat_map(Stage::names))
}

/// The shadow pass's targets, when the pack has a `shadow` program.
struct ShadowTargets {
    extent: rhi::Extent,
    /// `shadowtex0`: everything the shadow pass drew.
    depth: rhi::backend::Texture,
    /// `shadowtex1`: `shadowtex0` copied before translucents.
    depth_opaque: rhi::backend::Texture,
    /// The `shadowcolor` buffers a program uses.
    colors: BTreeMap<u8, ShadowColor>,
    /// `PommeFrame` seen from the sun or moon.
    frame_buffers: Vec<rhi::backend::Buffer>,
}

struct ShadowColor {
    texture: rhi::backend::Texture,
    format: rhi::TextureFormat,
    clear: Clear,
}

/// A colortex buffer: two textures, flipped between when a full-screen pass
/// writes what it reads.
struct Buffer {
    /// Eternal: one texture for a buffer no full-screen pass writes (only
    /// geometry draws into it, or nothing does), which never flips; two for
    /// the rest. A screen-size texture each, so this saves 8-33 MB per such
    /// buffer at 1080p-4K.
    textures: Vec<rhi::backend::Texture>,
    format: rhi::TextureFormat,
    /// Eternal: `size.buffer.<name>`, the textures' size against the screen.
    size: BufferSize,
    /// Eternal: mip levels, more than one when a program sets
    /// `<buffer>MipmapEnabled`; level 0 is the one drawn into.
    mips: u32,
    /// Which of `textures` holds the latest contents.
    current: usize,
    clear: Clear,
}

impl Buffer {
    /// The texture that holds the latest contents, or with `flip` the one a
    /// full-screen pass writes, which is the same one for a buffer that
    /// never flips.
    fn side(&self, flip: bool) -> &rhi::backend::Texture {
        &self.textures[(self.current + usize::from(flip)) % self.textures.len()]
    }
}

/// Eternal: Iris's `size.buffer.<name> = <width> <height>`: a fraction of
/// the screen when either value has a decimal point, else pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
enum BufferSize {
    Screen,
    Relative(f32, f32),
    Absolute(u32, u32),
}

impl BufferSize {
    fn parse(value: Option<&str>) -> Self {
        let Some(value) = value else {
            return Self::Screen;
        };
        let mut parts = value.split_whitespace();
        let (Some(w), Some(h), None) = (parts.next(), parts.next(), parts.next()) else {
            return Self::Screen;
        };
        if w.contains('.') || h.contains('.') {
            match (w.parse::<f32>(), h.parse::<f32>()) {
                (Ok(w), Ok(h)) if w > 0.0 && h > 0.0 => Self::Relative(w, h),
                _ => Self::Screen,
            }
        } else {
            match (w.parse::<u32>(), h.parse::<u32>()) {
                (Ok(w), Ok(h)) if w > 0 && h > 0 => Self::Absolute(w, h),
                _ => Self::Screen,
            }
        }
    }

    fn extent(self, screen: rhi::Extent) -> rhi::Extent {
        let scaled = |n: u32, f: f32| ((n as f32 * f).ceil() as u32).max(1);
        match self {
            Self::Screen => screen,
            Self::Relative(w, h) => rhi::Extent {
                width: scaled(screen.width, w),
                height: scaled(screen.height, h),
            },
            Self::Absolute(width, height) => rhi::Extent { width, height },
        }
    }
}

/// Eternal: Iris's `scale.<program> = <scale> [<x> <y>]`: the program draws
/// into that fraction of its buffers, from that offset (fractions too).
fn program_scale(value: Option<&str>) -> Option<[f32; 3]> {
    let mut parts = value?.split_whitespace().map(|v| v.parse::<f32>().ok());
    let scale = parts.next()??;
    let x = parts.next().flatten().unwrap_or(0.0);
    let y = parts.next().flatten().unwrap_or(0.0);
    (scale > 0.0 && (scale != 1.0 || x != 0.0 || y != 0.0)).then_some([scale, x, y])
}

/// What a buffer clears to each frame.
#[derive(Clone, Copy)]
enum Clear {
    Keep,
    /// Iris's default for `colortex0`.
    FogColor,
    Color([f32; 4]),
}

pub struct PackRenderer {
    /// Eternal: the renderer's GPU timer, lent for the pack's frame so its
    /// stages show in the `gpu` breakdown (`None` when not lent).
    pub gpu_timer: Option<rhi::backend::GpuTimer>,
    dimension: String,
    extent: rhi::Extent,
    swapchain_targets: rhi::backend::PipelineTargets,
    buffers: BTreeMap<u8, Buffer>,
    /// `depthtex0`: everything drawn.
    depth: rhi::backend::Texture,
    /// `depthtex1`: `depthtex0` copied before translucents.
    depth_opaque: rhi::backend::Texture,
    /// Eternal: whether any program in this pack actually samples `depthtex1`/
    /// `depthtex2` (or `depthtex0` from a geometry pass) or `shadowtex1`. When
    /// false, the full-resolution depth copy before translucents is skipped.
    needs_opaque_depth: bool,
    needs_shadow_opaque_depth: bool,
    /// Eternal: distant terrain's depth (`dhDepthTex`), drawn by
    /// [`PackGeometry::Distant`]: made by [`Self::use_distant_depth`] only
    /// once the pack has `dh_terrain` and distant terrain is on; without it
    /// `dhDepthTex` reads `far_depth`, which a cleared one would equal.
    dh_depth: Option<rhi::backend::Texture>,
    /// Eternal: `dh_depth` was wanted at the last [`Self::use_distant_depth`];
    /// a resize remakes it only then.
    distant_depth_wanted: bool,
    /// Eternal: the identity of `depth` ([`FrameDepth::key`]).
    depth_key: u64,
    /// Eternal: set 2 of the distant programs, by the arena's generation and
    /// `depth_key`, with the frame it was last bound in.
    distant_sets: std::collections::HashMap<(u64, u64), (rhi::backend::BindGroup, u32)>,
    distant_layout: rhi::backend::BindGroupLayout,
    noise: rhi::backend::Texture,
    // Eternal: the pack's `texture.<stage>.<sampler>` images, and a repeating
    // linear sampler for them and `noisetex`.
    stage_textures: Vec<(String, String, rhi::backend::Texture)>,
    linear_repeat: rhi::backend::Sampler,
    /// 1×1 stand-ins: white color, and depth at the far plane for shadow maps.
    white: rhi::backend::Texture,
    /// Eternal: a 1x1x1 zero volume, what 3D samplers (a pack's custom
    /// images, which have no storage yet) read.
    zero_volume: rhi::backend::Texture,
    /// Eternal: `normals` and `specular` without LabPBR maps.
    flat_normal: rhi::backend::Texture,
    black: rhi::backend::Texture,
    /// Eternal: the resource packs' LabPBR atlases, when they have any. The
    /// pack is rebuilt with every new atlas, so these stay valid.
    pbr_atlas: Option<[rhi::backend::TextureHandle; 2]>,
    /// Eternal: `clouds` in `shaders.properties` isn't `off`: vanilla's
    /// clouds draw too, as Iris does.
    vanilla_clouds: bool,
    /// Eternal: the pack's `image.*` storage images.
    images: super::shaderpack_images::PackImages,
    /// Eternal: the pack's `bufferObject.*` storage buffers.
    buffer_objects: super::shaderpack_images::PackBuffers,
    /// Eternal: the pack's compute programs, by the name they run under.
    compute: BTreeMap<String, Vec<ComputeProgram>>,
    /// Eternal: the `setup` compute programs have run.
    setup_done: bool,
    /// Eternal: layouts, clears and uploads the next frame records first.
    first_use: FirstUse,
    /// Eternal: set 2 for each terrain arena, by its id: the sprites, block
    /// states and that arena's vertices, with the frame it was last bound
    /// in. One unused for [`ARENA_SET_FRAMES`] frames is freed.
    arena_sets: std::collections::HashMap<u64, (rhi::backend::BindGroup, u32)>,
    /// Eternal: the atlas's sprite rectangles, binding 0 of set 2.
    sprite_rects: rhi::backend::BindingResource,
    far_depth: rhi::backend::Texture,
    nearest: rhi::backend::Sampler,
    linear: rhi::backend::Sampler,
    /// Eternal: `linear` through every mip, for `MipmapEnabled` buffers.
    linear_mipped: rhi::backend::Sampler,
    /// `linear` and `nearest` comparing, for `sampler2DShadow`s.
    shadow: rhi::backend::Sampler,
    shadow_nearest: rhi::backend::Sampler,
    frame_buffers: Vec<rhi::backend::Buffer>,
    empty_layout: rhi::backend::BindGroupLayout,
    empty_group: rhi::backend::BindGroup,
    sprite_layout: rhi::backend::BindGroupLayout,
    sprite_group: rhi::backend::BindGroup,
    /// Eternal: set 2 binding 1, the up-face shade then every block state's
    /// `mc_Entity` (`write_block_states`), which terrain looks up by each
    /// vertex's block. `None` once destroyed.
    block_states: Option<rhi::backend::Buffer>,
    albedo_layout: rhi::backend::BindGroupLayout,
    /// The atlas as a set-3 albedo group, for terrain.
    pub atlas_group: rhi::backend::BindGroup,
    /// Eternal: a white texture as `gtexture`, for untextured geometry
    /// (vanilla's clouds).
    pub white_group: rhi::backend::BindGroup,
    geometry: BTreeMap<PackGeometry, Program>,
    /// Each stage's full-screen programs, by `Stage`.
    full_screen: [Vec<Program>; Stage::ALL.len()],
    final_pass: Option<Program>,
    lightmap: (rhi::backend::TextureHandle, rhi::backend::Sampler),
    shadow_settings: ShadowSettings,
    /// Eternal: `shadow.culling`: whether the shadow pass may skip what
    /// can't shadow the camera's view. A pack that voxelizes its shadow pass
    /// (colored light behind the camera) turns it off.
    shadow_view_cull: bool,
    pub shadow_casters: ShadowCasters,
    /// Iris's `sky` directive: whether the sky starts with the horizon.
    pub horizon: bool,
    shadow_targets: Option<ShadowTargets>,
    /// The shadow view's projection times model-view, from the last
    /// [`Self::prepare`].
    shadow_view_projection: Mat4,
    previous: Option<Previous>,
    frame_counter: u32,
    started: std::time::Instant,
    last_prepare: Option<std::time::Instant>,
    custom: CustomUniforms,
    /// `eyeBrightnessSmooth`, eased toward `eyeBrightness`.
    eye_brightness_smooth: Option<[f32; 2]>,
}

/// Eternal: a program sampling more textures than one stage of this GPU
/// may (16 on the weakest), refused rather than left undefined.
fn too_many_samplers(
    device: &rhi::backend::Device,
    path: &str,
    samplers: usize,
) -> Result<(), String> {
    if samplers > device.max_stage_samplers as usize {
        return Err(format!(
            "{path}: samples {samplers} textures; this GPU allows {}",
            device.max_stage_samplers
        ));
    }
    Ok(())
}

/// Which program [`PackRenderer::bind_samplers`] works on.
#[derive(Clone, Copy)]
enum ProgramRef {
    Geometry(PackGeometry),
    FullScreen(Stage, usize),
    Final,
}

/// Iris's `colortexNFormat` names onto the RHI's formats.
fn buffer_format(name: Option<&str>) -> rhi::TextureFormat {
    use rhi::TextureFormat as F;
    // Signed-normalised formats aren't always renderable in Vulkan; a float
    // format of the same channels keeps their sign.
    // TODO: integer formats, which also need integer samplers.
    let narrow = |f| rhi::backend::color_renderable(f) && !rhi::perf_off("formats");
    match name.unwrap_or("RGBA8") {
        "R8" => F::R8Unorm,
        "RG8" => F::Rg8Unorm,
        // Eternal: the narrow formats as the pack asked, where the device
        // renders them; every later pass reads them, so at 4K the bytes per
        // pixel are most of their cost.
        "R16" if narrow(F::R16Unorm) => F::R16Unorm,
        "RG16" if narrow(F::Rg16Unorm) => F::Rg16Unorm,
        "R8_SNORM" if narrow(F::R8Snorm) => F::R8Snorm,
        "RG8_SNORM" if narrow(F::Rg8Snorm) => F::Rg8Snorm,
        "RGBA16" | "RGB16" | "RGBA12" | "RGB12" | "RG16" | "R16"
            if rhi::backend::color_renderable(F::Rgba16Unorm) =>
        {
            F::Rgba16Unorm
        }
        // Eternal: where the device can't draw into unorm16, half floats
        // hold the same 0..1 range (slightly coarser near 1).
        "RGBA16" | "RGB16" | "RGBA12" | "RGB12" | "RG16" | "R16" => F::Rgba16Float,
        "RGB10_A2" => F::Rgb10a2Unorm,
        "R16F" | "R8_SNORM" | "R16_SNORM" => F::R16Float,
        "RG16F" | "RG8_SNORM" | "RG16_SNORM" => F::Rg16Float,
        // Eternal: as the pack asked, where the device renders it (half the
        // bytes of the float stand-in, which every later pass reads).
        "RGBA8_SNORM" | "RGB8_SNORM" if rhi::backend::snorm8_renderable() => F::Rgba8Snorm,
        "RGBA16F" | "RGB16F" | "RGBA8_SNORM" | "RGB8_SNORM" | "RGBA16_SNORM" | "RGB16_SNORM" => {
            F::Rgba16Float
        }
        "R32F" => F::R32Float,
        "RG32F" => F::Rg32Float,
        "RGBA32F" | "RGB32F" => F::Rgba32Float,
        "R11F_G11F_B10F" if rhi::backend::color_renderable(F::Rg11b10Float) => F::Rg11b10Float,
        "R11F_G11F_B10F" => F::Rgba16Float,
        // Eternal: integer buffers; the narrower signed ones widen.
        "R8UI" => F::R8Uint,
        "RG8UI" => F::Rg8Uint,
        "RGBA8UI" | "RGB8UI" => F::Rgba8Uint,
        "R16UI" => F::R16Uint,
        "RG16UI" => F::Rg16Uint,
        "RGBA16UI" | "RGB16UI" => F::Rgba16Uint,
        "R32UI" => F::R32Uint,
        "RG32UI" => F::Rg32Uint,
        "RGBA32UI" | "RGB32UI" => F::Rgba32Uint,
        "R8I" | "R16I" | "R32I" => F::R32Sint,
        "RG8I" | "RG16I" | "RG32I" => F::Rg32Sint,
        "RGBA8I" | "RGB8I" | "RGBA16I" | "RGB16I" | "RGBA32I" | "RGB32I" => F::Rgba32Sint,
        _ => F::Rgba8Unorm,
    }
}

/// Eternal: a pack's programs for one dimension, translated and compiled to
/// SPIR-V. Pure CPU work, so a worker can make it while the game draws.
pub struct PackPrograms {
    shadow_casters: ShadowCasters,
    gbuffers: Vec<(PackGeometry, CompiledProgram)>,
    full_screen: [Vec<CompiledProgram>; Stage::ALL.len()],
    final_pass: CompiledProgram,
    /// Eternal: the compute programs, by the name they run under.
    compute: Vec<(String, Vec<CompiledCompute>)>,
}

impl PackPrograms {
    pub fn compile(pack: &ShaderPack, dimension: &str) -> Result<Self, String> {
        use rayon::prelude::*;
        let started = std::time::Instant::now();
        let shadow_casters = ShadowCasters::read(pack);
        // Eternal: every program compiles on its own core; one after another
        // Complementary took about 3.5 s.
        let geometries: Vec<PackGeometry> = [
            PackGeometry::ShadowTerrain,
            PackGeometry::ShadowEntities,
            PackGeometry::ShadowBlockEntities,
            PackGeometry::ShadowWater,
            PackGeometry::SkyBasic,
            PackGeometry::SkyTextured,
            PackGeometry::Terrain,
            PackGeometry::Entities,
            PackGeometry::EntitiesTranslucent,
            PackGeometry::EntityEyes,
            PackGeometry::BlockEntities,
            PackGeometry::Particles,
            PackGeometry::Water,
            PackGeometry::ParticlesTranslucent,
            PackGeometry::Weather,
            PackGeometry::Items,
            PackGeometry::DamagedBlock,
            PackGeometry::Lines,
            PackGeometry::Clouds,
            PackGeometry::TextSeeThrough,
            PackGeometry::Text,
            PackGeometry::Distant,
            PackGeometry::DistantWater,
        ]
        .into_iter()
        .filter(|&g| shadow_casters.draws(g))
        .collect();
        let gbuffers: Vec<(PackGeometry, CompiledProgram)> = geometries
            .into_par_iter()
            .filter_map(|g| {
                let text = g.source(pack, dimension).transpose()?;
                Some(text.and_then(|t| {
                    shaderpack::compile(&t, g.vertices(), g.alpha_test()).map(|c| (g, c))
                }))
            })
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        let mut full_screen: [Vec<CompiledProgram>; Stage::ALL.len()] = Default::default();
        let names: Vec<(Stage, String)> = Stage::ALL
            .into_iter()
            .flat_map(|stage| stage.names().map(move |name| (stage, name)))
            .collect();
        // In the stage's own order, as `names` lists them.
        let compiled: Vec<(Stage, CompiledProgram)> = names
            .into_par_iter()
            .filter_map(|(stage, name)| {
                let text = pack.program(dimension, &name).transpose()?;
                Some(text.and_then(|t| {
                    shaderpack::compile(&t, Geometry::FullScreen, AlphaTest::OFF)
                        .map(|c| (stage, c))
                }))
            })
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        for (stage, program) in compiled {
            full_screen[stage as usize].push(program);
        }
        let final_pass = pack
            .program(dimension, "final")
            .map(|t| t.unwrap_or_else(shaderpack::copy_program))
            .and_then(|t| shaderpack::compile(&t, Geometry::Final, AlphaTest::OFF))
            .map_err(|e| e.to_string())?;

        let compute = compute_names()
            .map(|name| {
                let programs = pack.compute_programs(dimension, &name);
                (name, programs)
            })
            .filter(|(_, programs)| !programs.is_empty())
            .collect();
        tracing::info!(
            "Shader pack {dimension} programs compiled in {} ms",
            started.elapsed().as_millis()
        );
        Ok(Self {
            shadow_casters,
            gbuffers,
            full_screen,
            final_pass,
            compute,
        })
    }
}

impl PackRenderer {
    /// Compiles `pack`'s milestone-1 programs for `dimension` and builds
    /// their targets; an error disables the pack.
    pub fn new(
        device: &rhi::backend::Device,
        pack: &ShaderPack,
        dimension: &str,
        extent: rhi::Extent,
        swapchain_targets: rhi::backend::PipelineTargets,
        atlas: &TextureAtlas,
        lightmap: &Lightmap,
    ) -> Result<Self, String> {
        let programs = PackPrograms::compile(pack, dimension)?;
        Self::with_programs(
            device,
            pack,
            programs,
            dimension,
            extent,
            swapchain_targets,
            atlas,
            lightmap,
        )
    }

    /// Eternal: [`Self::new`] with the programs already compiled
    /// ([`PackPrograms::compile`], pure CPU, so a worker can run it); this is
    /// the GPU half and runs on the render thread.
    #[allow(clippy::too_many_arguments)]
    pub fn with_programs(
        device: &rhi::backend::Device,
        pack: &ShaderPack,
        programs: PackPrograms,
        dimension: &str,
        extent: rhi::Extent,
        swapchain_targets: rhi::backend::PipelineTargets,
        atlas: &TextureAtlas,
        lightmap: &Lightmap,
    ) -> Result<Self, String> {
        let PackPrograms {
            shadow_casters,
            gbuffers,
            full_screen,
            final_pass,
            compute,
        } = programs;
        // Targets: every buffer a program writes or reads, set up by the
        // `const` settings across all of them.
        let mut settings = TargetSettings::default();
        let mut used: Vec<u8> = Vec::new();
        let mut used_shadow: Vec<u8> = Vec::new();
        for (geometry, c) in gbuffers.iter().map(|(g, c)| (Some(*g), c)).chain(
            full_screen
                .iter()
                .flatten()
                .chain([&final_pass])
                .map(|c| (None, c)),
        ) {
            settings.read(&c.text);
            if geometry.is_some_and(PackGeometry::shadow) {
                used_shadow.extend(draw_buffers(c));
            } else {
                used.extend(draw_buffers(c));
            }
            for s in &c.interface.samplers {
                used.extend(buffer_index(&s.name));
                used_shadow.extend(shadow_buffer_index(&s.name));
            }
        }
        for list in [&mut used, &mut used_shadow] {
            list.sort_unstable();
            list.dedup();
        }
        // Eternal: buffers some full-screen program samples mipmapped.
        let mut mipmapped: Vec<u8> = full_screen
            .iter()
            .flatten()
            .flat_map(|c| mipmapped_buffers(&c.text))
            .collect();
        mipmapped.sort_unstable();
        mipmapped.dedup();
        // Eternal: the buffers a full-screen pass writes, the only ones that
        // flip and so need a second texture. Geometry passes draw into the
        // current texture, and Iris flips nothing after them (no
        // `flip.<pass>.<buffer>` directives are read here).
        let mut flipped: Vec<u8> = full_screen
            .iter()
            .flatten()
            .flat_map(draw_buffers)
            .collect();
        flipped.sort_unstable();
        flipped.dedup();
        // Eternal: every layout and upload below is recorded on the first
        // frame that draws the pack, not submitted and waited on here.
        let mut first_use = FirstUse::default();
        let shadow_targets = gbuffers.iter().any(|(g, _)| g.shadow()).then(|| {
            let size = settings.shadow.resolution.clamp(1, device.max_texture_size);
            let extent = rhi::Extent {
                width: size,
                height: size,
            };
            let shadowcolor = &settings.shadowcolor;
            ShadowTargets {
                extent,
                depth: create_depth(device, &mut first_use, extent),
                depth_opaque: create_depth(device, &mut first_use, extent),
                colors: used_shadow
                    .iter()
                    .map(|&i| {
                        let format = buffer_format(shadowcolor.formats.get(&i).map(String::as_str));
                        let color = ShadowColor {
                            texture: create_color(device, &mut first_use, extent, format, false),
                            format,
                            clear: buffer_clear(shadowcolor, i, Clear::Color([1.0; 4])),
                        };
                        (i, color)
                    })
                    .collect(),
                frame_buffers: create_frame_buffers(device),
            }
        });

        let nearest = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);
        let linear = rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR);
        let linear_mipped =
            rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR.with_mips(16));
        // Eternal: read before `this` is built.
        let custom_textures = pack.custom_textures();
        let compare = |desc| {
            rhi::backend::create_sampler(
                device,
                &rhi::SamplerDesc {
                    compare: Some(rhi::CompareFunction::LessEqual),
                    ..desc
                },
            )
        };
        let shadow = compare(rhi::SamplerDesc::LINEAR);
        let shadow_nearest = compare(rhi::SamplerDesc::NEAREST);
        let empty_layout = rhi::backend::create_bind_group_layout(device, &[]);
        let empty_group = device.create_bind_group(empty_layout, &[]);
        // Eternal: distant terrain's quads, models, tints, draw positions and
        // model atlas, then the chunks' depth the fragments give way to.
        let distant_layout = rhi::backend::create_bind_group_layout(
            device,
            &[
                rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::VERTEX),
                rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::VERTEX),
                rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::VERTEX),
                rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::VERTEX),
                rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::VERTEX),
                rhi::BindGroupLayoutEntry::sampler(rhi::ShaderStages::VERTEX),
                rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::FRAGMENT),
                rhi::BindGroupLayoutEntry::sampler(rhi::ShaderStages::FRAGMENT),
            ],
        );
        let sprite_layout = rhi::backend::create_bind_group_layout(
            device,
            &[
                rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::VERTEX),
                rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::VERTEX),
                // Eternal: the arena's vertices, which `at_midBlock` finds
                // each quad's block from.
                rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::VERTEX),
            ],
        );
        let mut block_states = rhi::backend::Buffer::new(
            device,
            "pack_block_states",
            BLOCK_STATES_BYTES,
            rhi::BufferUsages::STORAGE,
            rhi::MemoryLocation::Host,
        );
        // Until the game hands over the table: no ids, full shade.
        block_states.zero();
        block_states.write(bytemuck::bytes_of(&[1.0f32, 0.0, 0.0, 0.0]));
        let sprite_rects =
            rhi::backend::BindingResource::storage(&atlas.sprite_rects, atlas.sprite_rects_bytes());
        let sprite_group = device.create_bind_group(
            sprite_layout,
            &[
                (
                    0,
                    rhi::backend::BindingResource::storage(
                        &atlas.sprite_rects,
                        atlas.sprite_rects_bytes(),
                    ),
                ),
                (
                    1,
                    rhi::backend::BindingResource::storage(&block_states, BLOCK_STATES_BYTES),
                ),
                // Eternal: no arena: too short for a quad, so `at_midBlock`
                // reads zero (moving blocks, before the first arena).
                (2, rhi::backend::BindingResource::storage(&block_states, 16)),
            ],
        );
        let albedo_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let atlas_group = util::create_texture_group(
            device,
            albedo_layout,
            atlas.texture.handle(),
            atlas.sampler,
        );
        let white_texture = create_white(device, &mut first_use);
        let white_group = util::create_texture_group(
            device,
            albedo_layout,
            white_texture.handle(),
            atlas.sampler,
        );
        let frame_buffers = create_frame_buffers(device);
        let noise = match &custom_textures.noise {
            Some(image) => upload_pack_image(device, &mut first_use, "pack_noise", image),
            None => create_noise(device, &mut first_use),
        };
        let stage_textures = custom_textures
            .stages
            .iter()
            .map(|t| {
                (
                    t.stage.clone(),
                    t.sampler.clone(),
                    upload_pack_image(device, &mut first_use, "pack_texture", &t.image),
                )
            })
            .collect();

        let mut this = Self {
            gpu_timer: None, // Eternal:
            dimension: dimension.to_owned(),
            extent,
            swapchain_targets,
            buffers: BTreeMap::new(),
            depth: create_depth(device, &mut first_use, extent),
            depth_opaque: create_depth(device, &mut first_use, extent),
            needs_opaque_depth: false,
            needs_shadow_opaque_depth: false,
            dh_depth: None,
            distant_depth_wanted: false,
            depth_key: next_depth_key(),
            distant_sets: Default::default(),
            distant_layout,
            noise,
            stage_textures,
            linear_repeat: rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR_REPEAT),
            white: white_texture,
            zero_volume: create_zero_volume(device, &mut first_use),
            flat_normal: first_use.create_sampled_texture(
                device,
                "pack_flat_normal",
                &[127, 127, 255, 255],
                1,
                1,
            ),
            black: first_use.create_sampled_texture(device, "pack_black", &[0; 4], 1, 1),
            pbr_atlas: atlas.pbr.as_ref().map(|[n, s]| [n.handle(), s.handle()]),
            vanilla_clouds: pack.property("clouds").is_none_or(|v| v.trim() != "off"),
            images: super::shaderpack_images::PackImages::new(device, &pack.images, extent),
            buffer_objects: super::shaderpack_images::PackBuffers::new(
                device,
                pack.buffer_objects(extent.width, extent.height),
            ),
            compute: BTreeMap::new(),
            setup_done: false,
            arena_sets: Default::default(),
            sprite_rects,
            far_depth: create_far_depth(device, &mut first_use),
            nearest,
            linear,
            linear_mipped,
            shadow,
            shadow_nearest,
            frame_buffers,
            empty_layout,
            empty_group,
            sprite_layout,
            sprite_group,
            block_states: Some(block_states),
            albedo_layout,
            atlas_group,
            white_group,
            geometry: BTreeMap::new(),
            full_screen: Default::default(),
            final_pass: None,
            lightmap: lightmap.texture(),
            shadow_settings: settings.shadow.clone(),
            shadow_view_cull: shadow_view_cull(pack.property("shadow.culling")),
            shadow_casters,
            horizon: pack.property_bool("sky", true),
            shadow_targets,
            shadow_view_projection: Mat4::IDENTITY,
            previous: None,
            frame_counter: 0,
            started: std::time::Instant::now(),
            last_prepare: None,
            custom: pack.custom_uniforms.clone(),
            eye_brightness_smooth: None,
            first_use,
        };

        for index in used.into_iter().filter(|&i| (i as usize) < BUFFERS) {
            let colortex = &settings.colortex;
            let format = buffer_format(colortex.formats.get(&index).map(String::as_str));
            let size = BufferSize::parse(buffer_property(pack, "size.buffer", index));
            if size != BufferSize::Screen {
                tracing::info!("Shader pack buffer colortex{index}: size {size:?}");
            }
            // Eternal: integer buffers can't be filtered into mips.
            let mipped = mipmapped.contains(&index) && !format.is_integer();
            let clear = buffer_clear(
                colortex,
                index,
                match index {
                    0 => Clear::FogColor,
                    1 => Clear::Color([1.0; 4]),
                    _ => Clear::Color([0.0; 4]),
                },
            );
            let sides = if flipped.contains(&index) { 2 } else { 1 };
            this.buffers.insert(
                index,
                Buffer {
                    textures: (0..sides)
                        .map(|_| {
                            create_color(
                                device,
                                &mut this.first_use,
                                size.extent(extent),
                                format,
                                mipped,
                            )
                        })
                        .collect(),
                    format,
                    size,
                    mips: if mipped {
                        mip_count(size.extent(extent))
                    } else {
                        1
                    },
                    current: 0,
                    clear,
                },
            );
        }

        match this
            .build_programs(device, gbuffers, full_screen, final_pass)
            .and_then(|()| this.build_compute(device, compute))
        {
            Ok(()) => {
                tracing::info!(
                    "Shader pack programs built; {} KB of SPIR-V and source freed",
                    FREED_BYTES.swap(0, std::sync::atomic::Ordering::Relaxed) / 1024
                );
                // Eternal: check which opaque depth copies any program actually
                // reads, so packs that don't sample `depthtex1`/`shadowtex1`
                // skip the full-resolution depth blit every frame.
                let mut needs_depth = false;
                let mut needs_shadow_depth = false;
                let scan = |samplers: &[eternal_shaderpack::glsl::translate::Sampler],
                            full_screen: bool,
                            nd: &mut bool,
                            nsd: &mut bool| {
                    let watershadow = samplers.iter().any(|s| s.name == "watershadow");
                    for s in samplers {
                        match s.name.as_str() {
                            "depthtex1" | "depthtex2" => *nd = true,
                            "depthtex0" | "gdepthtex" if !full_screen => *nd = true,
                            "shadowtex1" | "shadowtex1HW" => *nsd = true,
                            "shadow" if watershadow => *nsd = true,
                            _ => {}
                        }
                    }
                };
                for program in this.geometry.values() {
                    scan(
                        &program.compiled.interface.samplers,
                        false,
                        &mut needs_depth,
                        &mut needs_shadow_depth,
                    );
                }
                for program in this
                    .full_screen
                    .iter()
                    .flatten()
                    .chain(this.final_pass.iter())
                {
                    scan(
                        &program.compiled.interface.samplers,
                        true,
                        &mut needs_depth,
                        &mut needs_shadow_depth,
                    );
                }
                for program in this.compute.values().flatten() {
                    scan(
                        &program.compiled.interface.samplers,
                        true,
                        &mut needs_depth,
                        &mut needs_shadow_depth,
                    );
                }
                this.needs_opaque_depth = needs_depth;
                this.needs_shadow_opaque_depth = needs_shadow_depth;
                // Eternal: `scale.<program>` for the full-screen programs.
                for program in this.full_screen.iter_mut().flatten() {
                    let name = program.compiled.path.rsplit('/').next().unwrap_or_default();
                    program.scale = program_scale(pack.property(&format!("scale.{name}")));
                    if let Some(scale) = program.scale {
                        tracing::info!("Shader pack program {name}: scale {scale:?}");
                    }
                }
                Ok(this)
            }
            Err(e) => {
                this.destroy(device);
                Err(e)
            }
        }
    }

    fn build_programs(
        &mut self,
        device: &rhi::backend::Device,
        gbuffers: Vec<(PackGeometry, CompiledProgram)>,
        full_screen: [Vec<CompiledProgram>; Stage::ALL.len()],
        final_pass: CompiledProgram,
    ) -> Result<(), String> {
        for (geometry, compiled) in gbuffers {
            let program = self.program(device, compiled, Some(geometry))?;
            self.geometry.insert(geometry, program);
        }
        for (stage, programs) in full_screen.into_iter().enumerate() {
            for compiled in programs {
                let program = self.program(device, compiled, None)?;
                self.full_screen[stage].push(program);
            }
        }
        self.final_pass =
            Some(self.build(device, final_pass, self.swapchain_targets, None, vec![0])?);
        Ok(())
    }

    /// Eternal: the compute programs' pipelines. One that can't be made is
    /// left out with a warning, as Iris skips a program that fails.
    fn build_compute(
        &mut self,
        device: &rhi::backend::Device,
        compute: Vec<(String, Vec<CompiledCompute>)>,
    ) -> Result<(), String> {
        for (name, programs) in compute {
            let built: Vec<_> = programs
                .into_iter()
                .filter_map(|compiled| {
                    self.compute_program(device, compiled)
                        .inspect_err(|e| tracing::warn!("Shader pack: skipping {e}"))
                        .ok()
                })
                .collect();
            if !built.is_empty() {
                tracing::info!("Shader pack: {} compute program(s) for {name}", built.len());
                self.compute.insert(name, built);
            }
        }
        Ok(())
    }

    fn compute_program(
        &self,
        device: &rhi::backend::Device,
        compiled: CompiledCompute,
    ) -> Result<ComputeProgram, String> {
        too_many_samplers(device, &compiled.path, compiled.interface.samplers.len())?;
        let uniform_layout = rhi::backend::create_bind_group_layout(
            device,
            &[rhi::BindGroupLayoutEntry::uniform(
                rhi::ShaderStages::COMPUTE,
            )],
        );
        let sampler_entries: Vec<_> = compiled
            .interface
            .samplers
            .iter()
            .flat_map(|_| {
                [
                    rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::COMPUTE),
                    rhi::BindGroupLayoutEntry::sampler(rhi::ShaderStages::COMPUTE),
                ]
            })
            .collect();
        let sampler_layout = rhi::backend::create_bind_group_layout(device, &sampler_entries);
        let mut sets = vec![
            uniform_layout,
            sampler_layout,
            self.empty_layout,
            self.empty_layout,
        ];
        sets.extend(self.storage_layouts());
        let layout = rhi::backend::create_pipeline_layout(device, &sets, None);
        let pipeline = match rhi::backend::try_create_compute_pipeline(
            device,
            layout,
            &compiled.path,
            bytemuck::cast_slice(&compiled.spirv),
        ) {
            Ok(pipeline) => pipeline,
            Err(e) => {
                layout.destroy(device);
                uniform_layout.destroy(device);
                sampler_layout.destroy(device);
                return Err(format!("{}: {e}", compiled.path));
            }
        };
        let uniform_size = u64::from(compiled.interface.uniform_size);
        let uniform_buffers = util::create_per_frame_host_buffers(
            device,
            uniform_size,
            rhi::BufferUsages::UNIFORM,
            "pack_compute_uniforms",
        );
        let uniform_sets = uniform_buffers
            .iter()
            .map(|buffer| {
                device.create_bind_group(
                    uniform_layout,
                    &[(
                        0,
                        rhi::backend::BindingResource::uniform(buffer, uniform_size),
                    )],
                )
            })
            .collect();
        Ok(ComputeProgram {
            pipeline,
            layout,
            uniform_layout,
            sampler_layout,
            uniform_buffers,
            uniform_sets,
            sampler_sets: Vec::new(),
            compiled,
            custom_slots: None,
        })
    }

    /// Eternal: runs the compute programs under `name`, each after what was
    /// drawn and stored before it.
    fn run_compute(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        name: &str,
    ) {
        let Some(count) = self.compute.get(name).map(Vec::len) else {
            return;
        };
        let stage = name
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .to_owned();
        for i in 0..count {
            let p = &self.compute[name][i];
            let bindings = self.sampler_bindings(&p.compiled.interface, &[], true, &stage, None);
            // Eternal: within 65535 each, the `maxComputeWorkGroupCount`
            // every driver allows; past it the dispatch is undefined.
            let groups = p
                .compiled
                .work_groups
                .count(p.compiled.local_size, self.extent.width, self.extent.height)
                .map(|n| n.min(65535));
            let storage = self.storage_groups();
            let empty = self.empty_group;
            let indirect = p
                .compiled
                .indirect
                // Eternal: Vulkan needs the three counts inside the buffer
                // and four-byte aligned; a pack's bad offset gets none.
                .filter(|&(index, offset)| {
                    self.buffer_objects.buffer_size(index).is_some_and(|size| {
                        offset % 4 == 0 && u64::from(offset).saturating_add(12) <= size
                    })
                })
                .and_then(|(index, offset)| Some((self.buffer_objects.buffer(index)?, offset)));
            let p = &mut self.compute.get_mut(name).expect("counted")[i];
            let layout = p.sampler_layout;
            let sampler_set = cached_set(&mut p.sampler_sets, bindings, |bindings| {
                device.create_bind_group(layout, bindings)
            });
            let mut sets = vec![p.uniform_sets[frame], sampler_set, empty, empty];
            sets.extend(storage);
            // What the passes before drew or stored, read here.
            encoder.transition_buffers_many(&[
                (rhi::BufferUse::ColorOutput, rhi::BufferUse::AnyShader),
                (rhi::BufferUse::AnyShader, rhi::BufferUse::AnyShader),
                (rhi::BufferUse::AnyShader, rhi::BufferUse::DrawInput),
            ]);
            match indirect {
                Some((buffer, offset)) => {
                    encoder.dispatch_sets_indirect(&p.pipeline, &sets, buffer, offset);
                }
                None => encoder.dispatch_sets(&p.pipeline, &sets, groups),
            }
        }
        self.images.barrier(encoder);
    }

    /// Eternal: the compute programs that open a frame: `setup` on the
    /// first, `begin` on every one. Called before the shadow pass.
    pub fn begin_compute(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
    ) {
        self.prune_arena_sets(device);
        if self.compute.is_empty() {
            return;
        }
        if !std::mem::replace(&mut self.setup_done, true) {
            for name in compute_names().take_while(|n| n.starts_with("setup")) {
                self.run_compute(device, encoder, frame, &name);
            }
        }
        for name in compute_names()
            .skip_while(|n| !n.starts_with("begin"))
            .take_while(|n| n.starts_with("begin"))
        {
            self.run_compute(device, encoder, frame, &name);
        }
    }

    /// Eternal: the table terrain looks `mc_Entity` and the flat shade up
    /// in. Written in place: a frame in flight may draw with part of the old
    /// table, for one frame, after a pack or dimension change.
    pub fn write_block_states(
        &mut self,
        _device: &rhi::backend::Device,
        states: &crate::shaderpack::block_ids::PackBlockIds,
    ) {
        let Some(buffer) = &mut self.block_states else {
            return;
        };
        let ids = states.states();
        let ids = &ids[..ids
            .len()
            .min(eternal_terrain::chunk::mesher::MAX_BLOCK_STATES)];
        buffer.write(bytemuck::bytes_of(&[states.up_shade, 0.0f32, 0.0, 0.0]));
        buffer.write_at(16, bytemuck::cast_slice(ids));
    }

    pub fn dimension(&self) -> &str {
        &self.dimension
    }

    /// Eternal: whether the pack draws `geometry` with a program of its own.
    pub fn has_geometry(&self, geometry: PackGeometry) -> bool {
        self.geometry.contains_key(&geometry)
    }

    /// Eternal: vanilla's clouds draw with this pack (`clouds` isn't `off`).
    pub fn vanilla_clouds(&self) -> bool {
        self.vanilla_clouds
    }

    /// Builds a program's pipeline: a geometry one draws into its buffers and
    /// the depth target, a full-screen one into its buffers alone.
    fn program(
        &self,
        device: &rhi::backend::Device,
        compiled: CompiledProgram,
        geometry: Option<PackGeometry>,
    ) -> Result<Program, String> {
        let shadow = geometry.is_some_and(PackGeometry::shadow);
        let buffers = draw_buffers(&compiled);
        let formats = buffers
            .iter()
            .map(|b| {
                let format = if shadow {
                    self.shadow_targets
                        .as_ref()
                        .and_then(|t| t.colors.get(b))
                        .map(|c| c.format)
                } else {
                    self.buffers.get(b).map(|buffer| buffer.format)
                };
                format.map(rhi::backend::texture_format).ok_or_else(|| {
                    let family = if shadow { "shadowcolor" } else { "colortex" };
                    format!(
                        "{}: writes {family}{b}, which isn't a buffer",
                        compiled.path
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        // Eternal: past the card's limits a pipeline is undefined, not an
        // error; refused here as a program that fails to build is.
        if formats.len() > device.max_color_targets as usize {
            return Err(format!(
                "{}: writes {} buffers; this GPU draws to at most {}",
                compiled.path,
                formats.len(),
                device.max_color_targets
            ));
        }
        let mut targets = match formats.split_first() {
            Some((&first, _)) => rhi::backend::PipelineTargets::new(first, geometry.is_some()),
            // Iris draws a shadow program that writes no buffers into depth
            // alone.
            None if shadow => rhi::backend::PipelineTargets::depth_only(),
            None => return Err(format!("{}: writes no buffers", compiled.path)),
        };
        for (slot, format) in targets.extra_colors.iter_mut().zip(formats.iter().skip(1)) {
            *slot = Some(*format);
        }
        self.build(device, compiled, targets, geometry, buffers)
    }

    fn build(
        &self,
        device: &rhi::backend::Device,
        compiled: CompiledProgram,
        targets: rhi::backend::PipelineTargets,
        geometry: Option<PackGeometry>,
        draw_buffers: Vec<u8>,
    ) -> Result<Program, String> {
        too_many_samplers(device, &compiled.path, compiled.interface.samplers.len())?;
        let uniform_layout = rhi::backend::create_bind_group_layout(
            device,
            &[
                rhi::BindGroupLayoutEntry::uniform(rhi::ShaderStages::VERTEX_FRAGMENT),
                rhi::BindGroupLayoutEntry::uniform(rhi::ShaderStages::VERTEX_FRAGMENT),
            ],
        );
        let sampler_entries: Vec<_> = compiled
            .interface
            .samplers
            .iter()
            .flat_map(|_| {
                [
                    rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::VERTEX_FRAGMENT),
                    rhi::BindGroupLayoutEntry::sampler(rhi::ShaderStages::VERTEX_FRAGMENT),
                ]
            })
            .collect();
        let sampler_layout = rhi::backend::create_bind_group_layout(device, &sampler_entries);
        let resources = if geometry.is_some_and(PackGeometry::terrain) {
            self.sprite_layout
        } else if geometry.is_some_and(PackGeometry::distant) {
            self.distant_layout
        } else {
            self.empty_layout
        };
        let sky = matches!(
            geometry,
            Some(PackGeometry::SkyBasic | PackGeometry::SkyTextured)
        );
        let push_constants = match geometry {
            // The block-entity push block: model, tint, overlay, uv params.
            Some(g)
                if matches!(
                    g.drawn(),
                    PackGeometry::BlockEntities | PackGeometry::Items | PackGeometry::DamagedBlock
                ) =>
            {
                Some(rhi::PushConstants {
                    visibility: rhi::ShaderStages::VERTEX,
                    size: 112,
                })
            }
            // Eternal: the terrain layer's alpha reference.
            Some(g) if g.drawn() == PackGeometry::Terrain => Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::FRAGMENT,
                size: eternal_shaderpack::alpha_test::LAYER_PUSH_SIZE,
            }),
            _ if sky => Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::VERTEX_FRAGMENT,
                size: SKY_PUSH_SIZE,
            }),
            // Eternal: the line's colour, screen size and width.
            Some(PackGeometry::Lines) => Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::VERTEX,
                size: super::block_outline::LINE_PUSH_SIZE,
            }),
            // Eternal: the cloud tint and grid offset.
            Some(PackGeometry::Clouds) => Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::VERTEX,
                size: super::clouds::CLOUD_PUSH_SIZE,
            }),
            Some(g) if g.distant() => Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::VERTEX_FRAGMENT,
                size: DISTANT_PUSH_SIZE,
            }),
            _ => None,
        };
        // Eternal: the pack's storage images, set 4 of every program when
        // the pack has any, so one bind serves them all.
        let mut sets = vec![
            uniform_layout,
            sampler_layout,
            resources,
            self.albedo_layout,
        ];
        sets.extend(self.storage_layouts());
        let layout = rhi::backend::create_pipeline_layout(device, &sets, push_constants);
        let vertex = bytemuck::cast_slice(&compiled.vertex);
        let fragment = bytemuck::cast_slice(&compiled.fragment);
        let entity_buffers = crate::renderer::pipelines::entity_renderer::INSTANCED_BUFFERS;
        let block_entity_buffers = [EntityVertex::BUFFER];
        let item_buffers = [super::item_entity::ITEM_VERTEX_BUFFER];
        let sky_buffers = [SkyVertex::BUFFER];
        let particle_buffers = [ParticleVertex::BUFFER];
        let line_buffers = [super::block_outline::LINE_VERTEX_BUFFER];
        let cloud_buffers = [super::clouds::CLOUD_FACE_BUFFER];
        let text_buffers = [super::world_text::WorldTextQuad::BUFFER];
        let vertex_buffers: &[rhi::VertexBufferLayout] = match geometry.map(PackGeometry::drawn) {
            Some(PackGeometry::SkyBasic | PackGeometry::SkyTextured) => &sky_buffers,
            Some(PackGeometry::Terrain | PackGeometry::Water) => &CHUNK_VERTEX_BUFFERS,
            Some(
                PackGeometry::Entities
                | PackGeometry::EntitiesTranslucent
                | PackGeometry::EntityEyes,
            ) => &entity_buffers,
            Some(PackGeometry::BlockEntities | PackGeometry::DamagedBlock) => &block_entity_buffers,
            Some(PackGeometry::Items) => &item_buffers,
            Some(
                PackGeometry::Particles
                | PackGeometry::ParticlesTranslucent
                | PackGeometry::Weather,
            ) => &particle_buffers,
            Some(PackGeometry::Lines) => &line_buffers,
            Some(PackGeometry::Clouds) => &cloud_buffers,
            Some(PackGeometry::Text | PackGeometry::TextSeeThrough) => &text_buffers,
            // Eternal: distant quads are read from storage by vertex index.
            Some(PackGeometry::Distant | PackGeometry::DistantWater) => &[],
            Some(_) => unreachable!("drawn geometries aren't shadow ones"),
            None => &[],
        };
        let desc = rhi::RenderPipelineDesc {
            // The pack draws in OpenGL's orientation, which Vulkan flips:
            // front faces wind the other way round. Iris draws the shadow
            // pass unculled.
            cull_mode: match geometry {
                Some(PackGeometry::Terrain) => rhi::CullMode::Back,
                _ => rhi::CullMode::None,
            },
            front_face: rhi::FrontFace::Cw,
            // Vanilla's sky and `EYES` write no depth.
            // Eternal: nor do rain and snow (`rain.depth` defaults off).
            depth: geometry.map(|g| {
                if g == PackGeometry::DamagedBlock {
                    // Eternal: vanilla's crumbling offset, no depth write.
                    rhi::DepthState {
                        bias: Some(rhi::DepthBias {
                            constant: -10,
                            slope: -1.0,
                        }),
                        ..rhi::DepthState::READ_ONLY
                    }
                } else if g == PackGeometry::TextSeeThrough {
                    // Vanilla `TEXT_SEE_THROUGH`: drawn over everything,
                    // writing no depth.
                    rhi::DepthState {
                        write: false,
                        compare: rhi::CompareFunction::Always,
                        bias: None,
                    }
                } else if sky
                    || matches!(
                        g,
                        PackGeometry::EntityEyes
                            | PackGeometry::Weather
                            | PackGeometry::Lines
                            | PackGeometry::Text
                    )
                {
                    rhi::DepthState::READ_ONLY
                } else {
                    rhi::DepthState::WRITE
                }
            }),
            blend: match geometry {
                Some(PackGeometry::EntityEyes) => Some(SPIDER_EYES_BLEND),
                // Eternal: vanilla's `CRUMBLING` multiply.
                Some(PackGeometry::DamagedBlock) => Some(rhi::BlendState {
                    color: rhi::BlendComponent {
                        src: rhi::BlendFactor::DstColor,
                        dst: rhi::BlendFactor::SrcColor,
                    },
                    alpha: rhi::BlendComponent::REPLACE,
                }),
                Some(g)
                    if sky
                        || g.water()
                        || matches!(
                            g,
                            PackGeometry::EntitiesTranslucent
                                | PackGeometry::ParticlesTranslucent
                                | PackGeometry::Weather
                                | PackGeometry::Lines
                                | PackGeometry::Clouds
                                | PackGeometry::Text
                                | PackGeometry::TextSeeThrough
                                | PackGeometry::DistantWater
                        ) =>
                {
                    Some(rhi::BlendState::TRANSLUCENT)
                }
                _ => None,
            },
            // As the normal sky does, so the disc has no cracks.
            depth_clamp: sky,
            ..rhi::RenderPipelineDesc::new(&compiled.path, vertex, fragment, vertex_buffers)
        };
        // Eternal: solid terrain's copy of the program with early depth
        // tests (`shaderpack::early_z`), drawn before cutout. Not the shadow
        // pass: measured at 4K it cost 0.2 ms more there.
        // Eternal: a fade into distant terrain keeps the copy for the near
        // sections (`early_z::Discards::DistanceFade`); a sky band showed
        // where its discards left depth behind.
        let discards = match geometry {
            Some(PackGeometry::Terrain) => {
                eternal_shaderpack::early_z::classify_discards(&compiled.interface.fragment)
            }
            _ => eternal_shaderpack::early_z::Discards::Other,
        };
        if geometry == Some(PackGeometry::Terrain) {
            tracing::debug!("{}: discards {discards:?}", compiled.path);
        }
        let fades = discards == eternal_shaderpack::early_z::Discards::DistanceFade
            && !rhi::perf_off("fade_split");
        let early_fragment = match geometry {
            Some(PackGeometry::Terrain)
                if rhi::perf_off("early_z_discard_check")
                    || discards != eternal_shaderpack::early_z::Discards::Other =>
            {
                eternal_shaderpack::early_z::with_early_fragment_tests(&compiled.fragment)
            }
            _ => None,
        };
        let variant = match geometry {
            _ if early_fragment.is_some() => Some(rhi::RenderPipelineDesc {
                fragment_shader: bytemuck::cast_slice(
                    early_fragment.as_deref().unwrap_or_default(),
                ),
                ..desc
            }),
            _ if sky => Some(rhi::RenderPipelineDesc {
                blend: Some(rhi::BlendState::OVERLAY),
                ..desc
            }),
            Some(PackGeometry::Entities) => Some(rhi::RenderPipelineDesc {
                blend: Some(SWIRL_BLEND),
                ..desc
            }),
            Some(PackGeometry::EntitiesTranslucent) => Some(rhi::RenderPipelineDesc {
                cull_mode: rhi::CullMode::Back,
                ..desc
            }),
            _ => None,
        };
        // Eternal: cutout terrain's depth pre-pass and shading pass.
        let cutout = early_fragment.as_deref().map(|early| {
            (
                rhi::RenderPipelineDesc {
                    write_color: false,
                    ..desc
                },
                rhi::RenderPipelineDesc {
                    fragment_shader: bytemuck::cast_slice(early),
                    depth: Some(rhi::DepthState::READ_ONLY),
                    ..desc
                },
            )
        });
        let pipelines = rhi::backend::try_create_render_pipeline(device, targets, layout, &desc)
            .and_then(|pipeline| {
                let variant = variant
                    .map(|desc| {
                        rhi::backend::try_create_render_pipeline(device, targets, layout, &desc)
                    })
                    .transpose()
                    .inspect_err(|_| pipeline.destroy(device))?;
                // A device that can't make the pair just shades cutout the
                // usual way.
                let cutout = cutout.and_then(|(pre, main)| {
                    let pre =
                        rhi::backend::try_create_render_pipeline(device, targets, layout, &pre)
                            .ok()?;
                    match rhi::backend::try_create_render_pipeline(device, targets, layout, &main) {
                        Ok(main) => Some((pre, main)),
                        Err(_) => {
                            pre.destroy(device);
                            None
                        }
                    }
                });
                Ok((pipeline, variant, cutout))
            });
        let (pipeline, variant, cutout) = match pipelines {
            Ok(pipelines) => pipelines,
            Err(e) => {
                layout.destroy(device);
                uniform_layout.destroy(device);
                sampler_layout.destroy(device);
                return Err(format!("{}: {e}", compiled.path));
            }
        };
        let uniform_size = u64::from(compiled.interface.uniform_size);
        let uniform_buffers = util::create_per_frame_host_buffers(
            device,
            uniform_size,
            rhi::BufferUsages::UNIFORM,
            "pack_uniforms",
        );
        let frame_buffers = match &self.shadow_targets {
            Some(targets) if geometry.is_some_and(PackGeometry::shadow) => &targets.frame_buffers,
            _ => &self.frame_buffers,
        };
        let uniform_sets = (0..MAX_FRAMES_IN_FLIGHT)
            .map(|frame| {
                device.create_bind_group(
                    uniform_layout,
                    &[
                        (
                            0,
                            rhi::backend::BindingResource::uniform(
                                &uniform_buffers[frame],
                                uniform_size,
                            ),
                        ),
                        (
                            1,
                            rhi::backend::BindingResource::uniform(
                                &frame_buffers[frame],
                                size_of::<FrameUniform>() as u64,
                            ),
                        ),
                    ],
                )
            })
            .collect();
        Ok(Program {
            pipeline,
            variant,
            cutout,
            fades: fades && variant.is_some(),
            layout,
            uniform_layout,
            sampler_layout,
            uniform_buffers,
            uniform_sets,
            sampler_sets: Vec::new(),
            custom_slots: None,
            scale: None,
            mipmapped: mipmapped_buffers(&compiled.text),
            // Eternal: the pipelines are made, so the SPIR-V and the source
            // text (hundreds of KB a program) aren't needed again.
            compiled: CompiledProgram {
                path: {
                    FREED_BYTES.fetch_add(
                        compiled.text.capacity()
                            + 4 * (compiled.vertex.capacity() + compiled.fragment.capacity()),
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    compiled.path.clone()
                },
                vertex: Vec::new(),
                fragment: Vec::new(),
                text: String::new(),
                ..compiled
            },
            draw_buffers,
        })
    }

    /// What each of a program's samplers reads, by Iris's names.
    fn sampler_bindings(
        &self,
        interface: &Translated,
        mipmapped: &[u8],
        full_screen: bool,
        stage: &str,
        // Eternal: the bound texture's LabPBR `_n` / `_s` maps, which
        // `normals` and `specular` read (as Iris binds them): the block
        // atlas's, or an entity texture's; flat normals and no specular
        // without.
        pbr: Option<[rhi::backend::TextureHandle; 2]>,
    ) -> SamplerBindings {
        use rhi::backend::BindingResource as R;
        let mut bindings = Vec::new();
        let watershadow = interface.samplers.iter().any(|s| s.name == "watershadow");
        for s in &interface.samplers {
            let name = s.name.as_str();
            let colortex = buffer_index(name)
                .or((full_screen && matches!(name, "tex" | "texture")).then_some(0));
            // Eternal: `texture.<stage>.<sampler>` replaces what the sampler
            // reads.
            let custom = self
                .stage_textures
                .iter()
                .find(|(st, sa, _)| st == stage && sa == name);
            let (texture, sampler) = if let Some((_, _, texture)) = custom {
                (texture.handle(), self.linear_repeat)
            } else if let Some(buffer) = colortex.and_then(|i| self.buffers.get(&i)) {
                // Eternal: through its mips where the program asks for them.
                let sampler = if buffer.format.is_integer() {
                    self.nearest // Eternal: integer formats can't be filtered
                } else if buffer.mips > 1 && mipmapped.contains(&colortex.unwrap_or(0)) {
                    self.linear_mipped
                } else {
                    self.linear
                };
                (buffer.side(false).handle(), sampler)
            } else if let Some(shadow) = self.shadow_map(name, watershadow) {
                shadow
            } else if let Some((texture, integer)) = self.images.sampled(name) {
                // Eternal: a pack image, read in the layout it stays in.
                let sampler = if integer { self.nearest } else { self.linear };
                bindings.push((s.binding, R::TextureGeneral(texture)));
                bindings.push((s.binding + 1, R::Sampler(sampler)));
                continue;
            } else {
                match name {
                    // Geometry passes draw into `depthtex0`, so they read
                    // the copy.
                    "depthtex0" | "gdepthtex" if full_screen => (self.depth.handle(), self.nearest),
                    "depthtex0" | "gdepthtex" | "depthtex1" | "depthtex2" => {
                        (self.depth_opaque.handle(), self.nearest)
                    }
                    // Eternal: distant terrain's depth, after its passes;
                    // the far plane in the geometry passes.
                    "dhDepthTex" | "dhDepthTex0" | "dhDepthTex1" if full_screen => (
                        self.dh_depth.as_ref().unwrap_or(&self.far_depth).handle(),
                        self.nearest,
                    ),
                    "dhDepthTex" | "dhDepthTex0" | "dhDepthTex1" => {
                        (self.far_depth.handle(), self.nearest)
                    }
                    "lightmap" => self.lightmap,
                    "noisetex" => (self.noise.handle(), self.linear_repeat),
                    // Eternal: the resource packs' LabPBR atlases, else flat
                    // normals and no specular, as Iris binds then.
                    "normals" => match pbr {
                        Some([normal, _]) => (normal, self.nearest),
                        None => (self.flat_normal.handle(), self.nearest),
                    },
                    "specular" => match pbr {
                        Some([_, specular]) => (specular, self.nearest),
                        None => (self.black.handle(), self.nearest),
                    },
                    // Eternal: custom images read zero.
                    _ if matches!(
                        s.kind,
                        SamplerKind::Tex3D | SamplerKind::ITex3D | SamplerKind::UTex3D
                    ) =>
                    {
                        (self.zero_volume.handle(), self.nearest)
                    }
                    _ if s.kind == SamplerKind::Tex2DShadow => {
                        (self.far_depth.handle(), self.shadow)
                    }
                    // TODO: the resource pack's LabPBR atlases and custom
                    // textures; they read white until then.
                    _ => (self.white.handle(), self.nearest),
                }
            };
            // A `sampler2DShadow` always compares, as Vulkan needs, keeping
            // its filter; Iris compares only with `shadowHardwareFiltering`
            // and leaves the read without it to the driver.
            let sampler = match s.kind {
                SamplerKind::Tex2DShadow if sampler == self.nearest => self.shadow_nearest,
                SamplerKind::Tex2DShadow => self.shadow,
                _ => sampler,
            };
            bindings.push((s.binding, R::Texture(texture)));
            bindings.push((s.binding + 1, R::Sampler(sampler)));
        }
        bindings
    }

    /// What the sampler `name` reads of the shadow pass: `shadow` is
    /// `shadowtex1` when the program also declares `watershadow`, as in Iris.
    fn shadow_map(
        &self,
        name: &str,
        watershadow: bool,
    ) -> Option<(rhi::backend::TextureHandle, rhi::backend::Sampler)> {
        let targets = self.shadow_targets.as_ref()?;
        let settings = &self.shadow_settings;
        let filter = |nearest: bool| if nearest { self.nearest } else { self.linear };
        let depth = |opaque: bool| {
            let texture = if opaque {
                &targets.depth_opaque
            } else {
                &targets.depth
            };
            let nearest = settings.depth_nearest[usize::from(opaque)];
            (texture.handle(), filter(nearest))
        };
        Some(match name {
            "shadowtex0" | "watershadow" | "shadowtex0HW" => depth(false),
            "shadowtex1" | "shadowtex1HW" => depth(true),
            "shadow" => depth(watershadow),
            _ => {
                let i = shadow_buffer_index(name)?;
                let color = targets.colors.get(&i)?;
                let nearest = settings.color_nearest.get(usize::from(i)) == Some(&true)
                    || color.format.is_integer();
                (color.texture.handle(), filter(nearest))
            }
        })
    }

    /// `sunPathRotation`, which tilts the sky's sun and moon too.
    pub fn sun_path_rotation(&self) -> f32 {
        self.shadow_settings.sun_path_rotation
    }

    /// The shadow view's projection times model-view, or `None` if the pack
    /// has no shadow pass.
    /// Eternal: the pack's shadow settings (distances, resolution).
    pub fn shadow_settings(&self) -> &ShadowSettings {
        &self.shadow_settings
    }

    /// Whether the shadow cull also drops sections that can't shadow the
    /// camera's view (`shadow.culling`).
    pub fn shadow_view_cull(&self) -> bool {
        self.shadow_view_cull
    }

    pub fn shadow_view_projection(&self) -> Option<Mat4> {
        self.shadow_targets
            .is_some()
            .then_some(self.shadow_view_projection)
    }

    /// Fills the frame's uniforms for every program.
    pub fn prepare(&mut self, frame: usize, data: &PackFrame) {
        self.first_use.frame_began(frame);
        let current = Previous {
            view: data.view,
            projection: data.projection,
            camera: data.camera,
        };
        let frame_uniform = |view: Mat4, projection: Mat4| FrameUniform {
            view: view.to_cols_array(),
            projection: projection.to_cols_array(),
            eye: data.eye.extend(0.0).to_array(),
            anchor: data.anchor.extend(0).to_array(),
            atlas_size: [
                data.atlas_size[0] as f32,
                data.atlas_size[1] as f32,
                0.0,
                0.0,
            ],
            fog: [data.fog[0], data.fog[1], 0.0, 0.0],
            fog_color: data.fog_color.extend(1.0).to_array(),
        };
        self.frame_buffers[frame].write(bytemuck::bytes_of(&frame_uniform(
            data.view,
            data.projection,
        )));
        let shadow = shadow_matrices(
            &self.shadow_settings,
            shadow_angle(data.sun_angle_degrees),
            data.camera,
        );
        self.shadow_view_projection = shadow.projection * shadow.model_view;
        if let Some(targets) = &mut self.shadow_targets {
            targets.frame_buffers[frame].write(bytemuck::bytes_of(&frame_uniform(
                shadow.model_view,
                shadow.projection,
            )));
        }

        let now = std::time::Instant::now();
        let frame_time = self
            .last_prepare
            .map_or(1.0 / 60.0, |last| (now - last).as_secs_f32());
        self.last_prepare = Some(now);
        // Iris's default `eyeBrightnessHalfLife`: a second each way.
        let eased = 0.5f32.powf(frame_time);
        let eye_brightness_smooth = match self.eye_brightness_smooth {
            Some(smooth) => {
                std::array::from_fn(|i| data.eye_light[i] + (smooth[i] - data.eye_light[i]) * eased)
            }
            None => data.eye_light,
        };
        self.eye_brightness_smooth = Some(eye_brightness_smooth);
        let values = UniformValues::new(
            data,
            self.previous.unwrap_or(current),
            shadow,
            self.sun_path_rotation(),
            self.extent,
            Timing {
                frame_counter: self.frame_counter,
                // Eternal: wrapped in f64; an f32 of the seconds since start
                // moved in 31 ms steps after 3 days (choppy water and wind).
                time_counter: (self.started.elapsed().as_secs_f64() % 3600.0) as f32,
                frame_time,
            },
            eye_brightness_smooth,
        );
        self.custom.evaluate(&|name| values.get(name), frame_time);
        // Eternal: Iris draws Distant Horizons' programs with its projection
        // as `gbufferProjection`, so a pack can turn `gl_FragCoord.z` back
        // into a distance (Complementary's `dh_terrain` fades distant terrain
        // in by it; with the chunks' projection it read too near and left a
        // band of sky past the chunks).
        let distant_values = values.with_distant_projection();
        let mut bytes = Vec::new();
        for (geometry, program) in self.geometry.iter_mut() {
            let values = if matches!(geometry, PackGeometry::Distant | PackGeometry::DistantWater) {
                &distant_values
            } else {
                &values
            };
            let interface = &program.compiled.interface;
            values.block(
                interface,
                &self.custom,
                &mut program.custom_slots,
                &mut bytes,
            );
            program.uniform_buffers[frame].write(&bytes);
        }
        for program in self
            .full_screen
            .iter_mut()
            .flatten()
            .chain(&mut self.final_pass)
        {
            let interface = &program.compiled.interface;
            values.block(
                interface,
                &self.custom,
                &mut program.custom_slots,
                &mut bytes,
            );
            program.uniform_buffers[frame].write(&bytes);
        }
        for program in self.compute.values_mut().flatten() {
            let interface = &program.compiled.interface;
            values.block(
                interface,
                &self.custom,
                &mut program.custom_slots,
                &mut bytes,
            );
            program.uniform_buffers[frame].write(&bytes);
        }
        self.previous = Some(current);
        self.frame_counter = self.frame_counter.wrapping_add(1);
    }

    /// The sampler set of `program` for what its samplers read now, made
    /// the first time those bindings come up.
    fn bind_samplers(
        &mut self,
        device: &rhi::backend::Device,
        program: ProgramRef,
        full_screen: bool,
        // Eternal: a texture's own `_n` / `_s` maps, over the block atlas's.
        texture_pbr: Option<[rhi::backend::TextureHandle; 2]>,
    ) -> Option<rhi::backend::BindGroup> {
        let stage = match program {
            ProgramRef::Geometry(g) if g.shadow() => "shadow",
            ProgramRef::Geometry(_) => "gbuffers",
            ProgramRef::FullScreen(Stage::Prepare, _) => "prepare",
            ProgramRef::FullScreen(Stage::Deferred, _) => "deferred",
            ProgramRef::FullScreen(Stage::Composite, _) => "composite",
            ProgramRef::Final => "final",
        };
        let block_atlas = matches!(
            program,
            ProgramRef::Geometry(
                PackGeometry::ShadowTerrain
                    | PackGeometry::ShadowWater
                    | PackGeometry::Terrain
                    | PackGeometry::Water
                    | PackGeometry::Particles
                    | PackGeometry::ParticlesTranslucent
                    | PackGeometry::Items
            )
        );
        let pbr = texture_pbr.or(self.pbr_atlas.filter(|_| block_atlas));
        let p = self.program_ref(program)?;
        let mipmapped: &[u8] = if full_screen { &p.mipmapped } else { &[] };
        let bindings =
            self.sampler_bindings(&p.compiled.interface, mipmapped, full_screen, stage, pbr);
        let program = self.program_mut(program)?;
        let layout = program.sampler_layout;
        Some(cached_set(
            &mut program.sampler_sets,
            bindings,
            |bindings| device.create_bind_group(layout, bindings),
        ))
    }

    /// Eternal: whether `gbuffers_terrain` fades chunks out by distance
    /// ([`PackBinding::fades`]), so the cull splits solid terrain in bands.
    pub fn terrain_fades(&self) -> bool {
        self.geometry
            .get(&PackGeometry::Terrain)
            .is_some_and(|program| program.fades)
    }

    fn program_ref(&self, program: ProgramRef) -> Option<&Program> {
        match program {
            ProgramRef::Geometry(g) => self.geometry.get(&g),
            ProgramRef::FullScreen(stage, i) => self.full_screen[stage as usize].get(i),
            ProgramRef::Final => self.final_pass.as_ref(),
        }
    }

    fn program_mut(&mut self, program: ProgramRef) -> Option<&mut Program> {
        match program {
            ProgramRef::Geometry(g) => self.geometry.get_mut(&g),
            ProgramRef::FullScreen(stage, i) => self.full_screen[stage as usize].get_mut(i),
            ProgramRef::Final => self.final_pass.as_mut(),
        }
    }

    /// Clears both textures of the buffers that clear each frame, the
    /// shadow buffers that do, and the depth targets.
    pub fn clear(&mut self, encoder: &rhi::backend::CommandEncoder, fog_color: Vec3) {
        // Eternal: targets and textures made since the last frame, first:
        // the clears below and every pass after expect their layouts.
        self.first_use.record(encoder);
        self.images.begin_frame(encoder);
        self.buffer_objects.begin_frame(encoder);
        let color = |clear| match clear {
            Clear::Keep => None,
            Clear::FogColor => Some(fog_color.extend(1.0).to_array()),
            Clear::Color(color) => Some(color),
        };
        let shadow = self.shadow_targets.as_ref();
        let cleared: Vec<(rhi::backend::TextureHandle, [f32; 4])> = self
            .buffers
            .values()
            .flat_map(|b| b.textures.iter().map(move |t| (t, b.clear, b.format)))
            .chain(
                shadow
                    .into_iter()
                    .flat_map(|s| s.colors.values().map(|c| (&c.texture, c.clear, c.format))),
            )
            .filter_map(|(t, clear, format)| {
                let color = color(clear)?;
                // Eternal: an integer target reads the clear's bits as
                // integers.
                Some((
                    t.handle(),
                    if format.is_integer() {
                        color.map(|c| f32::from_bits(c as i32 as u32))
                    } else {
                        color
                    },
                ))
            })
            .collect();
        let depths: Vec<_> = [&self.depth, &self.depth_opaque]
            .into_iter()
            .chain(&self.dh_depth)
            .chain(shadow.into_iter().flat_map(|s| [&s.depth, &s.depth_opaque]))
            .map(|d| d.handle())
            .collect();
        let transitions: Vec<_> = cleared
            .iter()
            .map(|(t, _)| TextureTransition::color(*t, TextureUse::ShaderRead, TextureUse::CopyDst))
            .chain(depths.iter().map(|&d| {
                TextureTransition::color(d, TextureUse::DepthRead, TextureUse::DepthCopyDst)
            }))
            .collect();
        encoder.transition_textures(&transitions);
        for (texture, color) in &cleared {
            encoder.clear_texture(*texture, rhi::TextureRange::BASE, *color);
        }
        for depth in depths {
            encoder.clear_depth(depth, 1.0);
        }
        encoder.transition_textures(&reversed(&transitions));
    }

    /// The depth target, its opaque copy and their extent: the screen's, or
    /// the shadow pass's.
    fn depths(
        &self,
        shadow: bool,
    ) -> (
        rhi::backend::TextureHandle,
        rhi::backend::TextureHandle,
        rhi::Extent,
    ) {
        match &self.shadow_targets {
            Some(t) if shadow => (t.depth.handle(), t.depth_opaque.handle(), t.extent),
            _ => (self.depth.handle(), self.depth_opaque.handle(), self.extent),
        }
    }

    /// Copies `depthtex0` into `depthtex1`, or `shadowtex0` into `shadowtex1`,
    /// as Iris does before the translucent geometry.
    pub fn copy_opaque_depth(&self, encoder: &rhi::backend::CommandEncoder, shadow: bool) {
        if shadow && !self.needs_shadow_opaque_depth {
            return;
        }
        if !shadow && !self.needs_opaque_depth {
            return;
        }
        let (depth, opaque, extent) = self.depths(shadow);
        let transitions = [
            TextureTransition::color(depth, TextureUse::DepthRead, TextureUse::DepthCopySrc),
            TextureTransition::color(opaque, TextureUse::DepthRead, TextureUse::DepthCopyDst),
        ];
        encoder.transition_textures(&transitions);
        encoder.copy_depth(depth, opaque, extent);
        encoder.transition_textures(&reversed(&transitions));
    }

    /// Eternal: copies `depthtex0` into `target`, a swapchain-sized depth
    /// image held as an attachment, so text drawn after the final pass tests
    /// against the pack's scene.
    pub fn copy_depth_to(
        &self,
        encoder: &rhi::backend::CommandEncoder,
        target: rhi::backend::TextureHandle,
    ) {
        let transitions = [
            TextureTransition::color(
                self.depth.handle(),
                TextureUse::DepthRead,
                TextureUse::DepthCopySrc,
            ),
            TextureTransition::color(
                target,
                TextureUse::DepthAttachment,
                TextureUse::DepthCopyDst,
            ),
        ];
        encoder.transition_textures(&transitions);
        // Eternal: the pack's rows run bottom-up; the swapchain's, top-down.
        encoder.copy_depth_flipped(self.depth.handle(), target, self.extent);
        encoder.transition_textures(&reversed(&transitions));
    }

    /// The color attachments for `buffers`: their current texture, or the
    /// other one when a full-screen pass `flips` them.
    fn attachments(&self, buffers: &[u8], flip: bool) -> Vec<rhi::backend::ColorAttachment> {
        buffers
            .iter()
            .map(|b| {
                let buffer = &self.buffers[b];
                attachment(buffer.side(flip), buffer.format)
            })
            .collect()
    }

    /// A geometry program's color attachments, its depth target and their
    /// extent.
    fn geometry_targets(
        &self,
        program: &Program,
        shadow: bool,
    ) -> (
        Vec<rhi::backend::ColorAttachment>,
        rhi::backend::TextureHandle,
        rhi::Extent,
    ) {
        let (depth, _, extent) = self.depths(shadow);
        let attachments = match &self.shadow_targets {
            Some(targets) if shadow => program
                .draw_buffers
                .iter()
                .map(|b| attachment(&targets.colors[b].texture, targets.colors[b].format))
                .collect(),
            _ => self.attachments(&program.draw_buffers, false),
        };
        (attachments, depth, extent)
    }

    /// Moves `attachments` between being sampled and being drawn into, with
    /// the `depth` target too.
    fn transition(
        &self,
        encoder: &rhi::backend::CommandEncoder,
        attachments: &[rhi::backend::ColorAttachment],
        depth: Option<rhi::backend::TextureHandle>,
        to_attachment: bool,
    ) {
        let between = |texture, read, write| {
            if to_attachment {
                TextureTransition::color(texture, read, write)
            } else {
                TextureTransition::color(texture, write, read)
            }
        };
        let mut transitions: Vec<_> = attachments
            .iter()
            .map(|a| {
                between(
                    a.texture,
                    TextureUse::ShaderRead,
                    TextureUse::ColorAttachment,
                )
            })
            .collect();
        if let Some(depth) = depth {
            transitions.push(between(
                depth,
                TextureUse::DepthRead,
                TextureUse::DepthAttachment,
            ));
        }
        encoder.transition_textures(&transitions);
    }

    fn begin(
        &self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        attachments: Vec<rhi::backend::ColorAttachment>,
        depth: Option<rhi::backend::TextureHandle>,
        extent: rhi::Extent,
    ) -> rhi::backend::RenderPassEncoder {
        let mut colors = attachments.into_iter();
        encoder.begin_render_pass(
            device,
            &rhi::backend::RenderPassDesc {
                color: colors.next(),
                extra_colors: colors.collect(),
                depth: depth.map(|texture| rhi::backend::DepthAttachment {
                    texture,
                    load: rhi::LoadOp::Load,
                    store: rhi::StoreOp::Store,
                }),
                extent,
            },
        )
    }

    /// Begins `geometry`'s pass into its program's buffers and depth target,
    /// the shadow pass's for a shadow geometry, with the program bound;
    /// `None` if the pack has no program for it.
    // TODO: Iris draws a geometry with no program, even through the fallback
    // chain, with its built-in fallback shader into colortex0.
    pub fn begin_geometry(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        geometry: PackGeometry,
    ) -> Option<(rhi::backend::RenderPassEncoder, PackBinding)> {
        let sampler_set =
            self.bind_samplers(device, ProgramRef::Geometry(geometry), false, None)?;
        let program = self.program_ref(ProgramRef::Geometry(geometry))?;
        let resources = if geometry.terrain() {
            self.sprite_group
        } else {
            self.empty_group
        };
        let binding = PackBinding {
            pipeline: program.pipeline,
            variant: program.variant,
            cutout: program.cutout,
            fades: program.fades,
            sets: [program.uniform_sets[frame], sampler_set, resources],
        };
        let (attachments, depth, extent) = self.geometry_targets(program, geometry.shadow());
        self.transition(encoder, &attachments, Some(depth), true);
        let mut pass = self.begin(device, encoder, attachments, Some(depth), extent);
        pass.set_pipeline(&binding.pipeline);
        pass.set_bind_groups(0, &binding.sets);
        self.bind_images(&mut pass);
        Some((pass, binding))
    }

    /// Eternal: a pass of `geometry`, distant terrain, into the pack's
    /// targets and its distant depth, with `draw`'s buffers bound and its
    /// push constants set; the caller issues the region's draws.
    pub fn begin_distant(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        geometry: PackGeometry,
        draw: &PackDistantDraw<'_>,
        projection: Mat4,
    ) -> Option<rhi::backend::RenderPassEncoder> {
        let sampler_set =
            self.bind_samplers(device, ProgramRef::Geometry(geometry), false, None)?;
        let key = (draw.inputs.arena_generation, self.depth_key);
        let now = self.frame_counter;
        let set = match self.distant_sets.get_mut(&key) {
            Some(entry) => {
                entry.1 = now;
                entry.0
            }
            None => {
                use rhi::backend::BindingResource as R;
                let inputs = &draw.inputs;
                let group = device.create_bind_group(
                    self.distant_layout,
                    &[
                        (0, R::storage(inputs.quads.0, inputs.quads.1)),
                        (1, R::storage(inputs.models, inputs.models.size())),
                        (2, R::storage(inputs.tints, inputs.tints.size())),
                        (3, R::storage(inputs.positions, inputs.positions.size())),
                        (4, R::Texture(inputs.model_atlas)),
                        (5, R::Sampler(self.linear_mipped)),
                        (6, R::Texture(self.depth.handle())),
                        (7, R::Sampler(self.nearest)),
                    ],
                );
                self.distant_sets.insert(key, (group, now));
                group
            }
        };
        let program = self.program_ref(ProgramRef::Geometry(geometry))?;
        let (pipeline, uniforms, draw_buffers) = (
            program.pipeline,
            program.uniform_sets[frame],
            program.draw_buffers.clone(),
        );
        let attachments = self.attachments(&draw_buffers, false);
        let depth = self.dh_depth.as_ref()?.handle();
        self.transition(encoder, &attachments, Some(depth), true);
        let mut pass = self.begin(device, encoder, attachments, Some(depth), self.extent);
        pass.set_pipeline(&pipeline);
        pass.set_bind_groups(0, &[uniforms, sampler_set, set]);
        self.bind_images(&mut pass);
        let mut push = projection.to_cols_array().to_vec();
        let section = draw.camera_section;
        push.extend([section.x, section.y, section.z, 0].map(|v| f32::from_bits(v as u32)));
        push.extend(draw.sub_pos.extend(0.0).to_array());
        pass.set_push_constants(
            rhi::ShaderStages::VERTEX_FRAGMENT,
            0,
            bytemuck::cast_slice(&push),
        );
        Some(pass)
    }

    /// Eternal: whether the pack draws distant terrain (`dh_terrain`).
    pub fn has_distant(&self) -> bool {
        self.geometry.contains_key(&PackGeometry::Distant)
    }

    /// Eternal: makes distant terrain's depth (`dhDepthTex`) the first frame
    /// distant terrain draws through the pack (`on`), before
    /// [`Self::clear`] clears it. A screen-size D32 target (8 MB at 1080p,
    /// 33 MB at 4K) a pack without `dh_terrain`, or with distant terrain
    /// off, never needs. Turning distant terrain off keeps it until the next
    /// resize or rebuild: a set made for it may still be in flight.
    pub fn use_distant_depth(&mut self, device: &rhi::backend::Device, on: bool) {
        // Eternal: called every frame the pack draws, with the device that
        // frees staging the last frame in this slot copied from.
        self.first_use.free_idle(device);
        let on = on && self.has_distant();
        self.distant_depth_wanted = on;
        if on && self.dh_depth.is_none() {
            self.dh_depth = Some(create_depth(device, &mut self.first_use, self.extent));
        }
    }

    /// Eternal: the pack's depth after the chunks, for distant terrain's
    /// setup pass.
    pub fn frame_depth(&self) -> super::distant::FrameDepth {
        super::distant::FrameDepth {
            texture: self.depth.handle(),
            resting: TextureUse::DepthRead,
            flipped: true,
            key: self.depth_key,
        }
    }

    /// Eternal: `geometry`'s sampler set with a texture's own LabPBR maps as
    /// `normals` and `specular`, for an entity texture that has them; made
    /// once per texture.
    pub fn pbr_sampler_set(
        &mut self,
        device: &rhi::backend::Device,
        geometry: PackGeometry,
        pbr: [rhi::backend::TextureHandle; 2],
    ) -> Option<rhi::backend::BindGroup> {
        self.bind_samplers(device, ProgramRef::Geometry(geometry), false, Some(pbr))
    }

    /// Eternal: binds set 2 with the arena `id`'s vertices, for terrain's
    /// `at_midBlock`.
    pub fn bind_arena(
        &mut self,
        device: &rhi::backend::Device,
        pass: &rhi::backend::RenderPassEncoder,
        id: u64,
        vertices: &rhi::backend::Buffer,
    ) {
        let Some(states) = &self.block_states else {
            return;
        };
        let frame = self.frame_counter;
        let layout = self.sprite_layout;
        let sprites = self.sprite_rects;
        let entry = self.arena_sets.entry(id).or_insert_with(|| {
            let group = device.create_bind_group(
                layout,
                &[
                    (0, sprites),
                    (
                        1,
                        rhi::backend::BindingResource::storage(states, BLOCK_STATES_BYTES),
                    ),
                    (
                        2,
                        rhi::backend::BindingResource::storage(vertices, vertices.size()),
                    ),
                ],
            );
            (group, frame)
        });
        entry.1 = frame;
        pass.set_bind_group(2, entry.0);
    }

    /// Eternal: set 2 with no arena's vertices, for what isn't arena
    /// terrain (moving blocks).
    pub fn sprite_group(&self) -> rhi::backend::BindGroup {
        self.sprite_group
    }

    /// Eternal: frees the arena sets no frame has bound for a while (their
    /// arena gone), once no frame in flight can still use them.
    fn prune_arena_sets(&mut self, device: &rhi::backend::Device) {
        let now = self.frame_counter;
        let stale: Vec<u64> = self
            .arena_sets
            .iter()
            .filter(|(_, (_, last))| now.wrapping_sub(*last) > ARENA_SET_FRAMES)
            .map(|(&id, _)| id)
            .collect();
        for id in stale {
            if let Some((group, _)) = self.arena_sets.remove(&id) {
                util::destroy_bind_groups(device, [group]);
            }
        }
        // Eternal: and the distant sets over an arena or depth since replaced.
        let stale: Vec<_> = self
            .distant_sets
            .iter()
            .filter(|(_, (_, last))| now.wrapping_sub(*last) > ARENA_SET_FRAMES)
            .map(|(&key, _)| key)
            .collect();
        for key in stale {
            if let Some((group, _)) = self.distant_sets.remove(&key) {
                util::destroy_bind_groups(device, [group]);
            }
        }
    }

    /// Eternal: binds the pack's storage images at their set, when it has
    /// any (every program's layout has the set then).
    fn bind_images(&self, pass: &mut rhi::backend::RenderPassEncoder) {
        let groups = self.storage_groups();
        if !groups.is_empty() {
            pass.set_bind_groups(super::shaderpack_images::IMAGE_SET, &groups);
        }
    }

    /// Eternal: the layouts after set 3: the images' (set 4) when the pack
    /// has images or buffers, then the buffers' (set 5) when it has those.
    fn storage_layouts(&self) -> Vec<rhi::backend::BindGroupLayout> {
        let mut layouts = Vec::new();
        if self.images.any() || self.buffer_objects.any() {
            layouts.push(self.images.layout);
        }
        if self.buffer_objects.any() {
            layouts.push(self.buffer_objects.layout);
        }
        layouts
    }

    /// Eternal: the sets for [`Self::storage_layouts`].
    fn storage_groups(&self) -> Vec<rhi::backend::BindGroup> {
        let mut groups = Vec::new();
        if self.images.any() || self.buffer_objects.any() {
            groups.extend(self.images.group());
        }
        if self.buffer_objects.any() {
            groups.extend(self.buffer_objects.group());
        }
        groups
    }

    /// Ends a [`Self::begin_geometry`] pass, leaving its targets readable.
    pub fn end_geometry(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        pass: rhi::backend::RenderPassEncoder,
        geometry: PackGeometry,
        frame: usize,
    ) {
        pass.end();
        if let Some(program) = self.program_ref(ProgramRef::Geometry(geometry)) {
            let (attachments, mut depth, _) = self.geometry_targets(program, geometry.shadow());
            if geometry.distant()
                && let Some(dh_depth) = &self.dh_depth
            {
                depth = dh_depth.handle();
            }
            self.transition(encoder, &attachments, Some(depth), false);
        }
        // Eternal: what it stored in the pack's images, for the next pass.
        self.images.barrier(encoder);
        // Eternal: ETERNAL_PACK_STAMPS=1 times each geometry pass.
        if detail_stamps()
            && let Some(timer) = &mut self.gpu_timer
        {
            timer.stamp(encoder, frame, geometry.stamp_label());
        }
    }

    /// Draws `draws` through `gbuffers_skybasic` and `gbuffers_skytextured`,
    /// a pass for each run of draws one program takes.
    pub fn draw_sky(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        sky: &SkyPipeline,
        draws: &[SkyDraw],
    ) {
        for run in draws.chunk_by(|a, b| a.stage.textured() == b.stage.textured()) {
            let geometry = if run[0].stage.textured() {
                PackGeometry::SkyTextured
            } else {
                PackGeometry::SkyBasic
            };
            let Some((mut pass, binding)) = self.begin_geometry(device, encoder, frame, geometry)
            else {
                continue;
            };
            for draw in run {
                let pipeline = binding.variant.filter(|_| draw.stage.overlay());
                pass.set_pipeline(&pipeline.unwrap_or(binding.pipeline));
                sky.record(&pass, draw, 3);
            }
            self.end_geometry(encoder, pass, geometry, frame);
        }
    }

    /// Runs `stage`'s passes.
    pub fn run_full_screen(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        stage: Stage,
    ) {
        // Eternal: what ran since the last stamp is named by the stage it
        // led up to; the stage's own passes by its name.
        let (before, after) = match stage {
            Stage::Prepare => ("pack shadow", "pack prepare"),
            Stage::Deferred => ("pack gbuffers", "pack deferred"),
            Stage::Composite => ("pack water", "pack composite"),
        };
        if let Some(timer) = &mut self.gpu_timer {
            timer.stamp(encoder, frame, before);
        }
        // Eternal: `shadowcomp` runs after the shadow pass, before prepare.
        if stage == Stage::Prepare && !self.compute.is_empty() {
            for name in compute_names()
                .skip_while(|n| !n.starts_with("shadowcomp"))
                .take_while(|n| n.starts_with("shadowcomp"))
            {
                self.run_compute(device, encoder, frame, &name);
            }
        }
        self.run_stage_passes(device, encoder, frame, stage);
        if let Some(timer) = &mut self.gpu_timer {
            timer.stamp(encoder, frame, after);
        }
    }

    fn run_stage_passes(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        stage: Stage,
    ) {
        // Eternal: each name's compute programs (`deferred1.csh`), then its
        // full-screen one (`deferred1.fsh`), in Iris's order.
        let mut next = 0;
        for name in stage.names() {
            self.run_compute(device, encoder, frame, &name);
            let Some(p) = self.full_screen[stage as usize].get(next) else {
                if self.compute.is_empty() {
                    break;
                }
                continue;
            };
            if program_name(&p.compiled.path) != name {
                continue;
            }
            self.run_full_screen_program(device, encoder, frame, stage, next);
            next += 1;
        }
    }

    /// Eternal: one full-screen program of `stage`'s, the `i`th it has.
    fn run_full_screen_program(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        stage: Stage,
        i: usize,
    ) {
        {
            let program = ProgramRef::FullScreen(stage, i);
            let Some(sampler_set) = self.bind_samplers(device, program, true, None) else {
                return;
            };
            let Some(p) = self.program_ref(program) else {
                return;
            };
            let (pipeline, uniform_set, written, scale) = (
                p.pipeline,
                p.uniform_sets[frame],
                p.draw_buffers.clone(),
                p.scale,
            );
            // Eternal: Iris makes the mips of a `MipmapEnabled` buffer from
            // its latest contents before the program reads it.
            for b in p.mipmapped.clone() {
                if let Some(buffer) = self.buffers.get(&b)
                    && buffer.mips > 1
                {
                    let extent = buffer.size.extent(self.extent);
                    make_mips(encoder, buffer.side(false), extent, buffer.mips);
                }
            }
            // Writes go to each buffer's other texture, so the pass still
            // reads the current one.
            let attachments = self.attachments(&written, true);
            self.transition(encoder, &attachments, None, true);
            // Eternal: the size of the buffers it writes (`size.buffer`), all
            // alike as Iris requires; the smallest if not.
            let extent = written
                .iter()
                .filter_map(|b| self.buffers.get(b))
                .map(|b| b.size.extent(self.extent))
                .min_by_key(|e| e.width as u64 * e.height as u64)
                .unwrap_or(self.extent);
            let mut pass = self.begin(device, encoder, attachments.clone(), None, extent);
            pass.set_pipeline(&pipeline);
            // Eternal: `scale.<program>`: GL's lower-left corner is row 0 in
            // these unflipped passes.
            if let Some([s, x, y]) = scale {
                let px = |n: u32, f: f32| (n as f32 * f).ceil() as u32;
                let (ox, oy) = (px(extent.width, x), px(extent.height, y));
                pass.set_viewport(rhi::Rect {
                    x: ox,
                    y: oy,
                    width: px(extent.width, s).clamp(1, extent.width.saturating_sub(ox).max(1)),
                    height: px(extent.height, s).clamp(1, extent.height.saturating_sub(oy).max(1)),
                });
            }
            pass.set_bind_groups(
                0,
                &[uniform_set, sampler_set, self.empty_group, self.atlas_group],
            );
            self.bind_images(&mut pass);
            pass.draw(3, 1, 0, 0);
            pass.end();
            self.transition(encoder, &attachments, None, false);
            self.images.barrier(encoder);
            // Eternal: ETERNAL_PACK_STAMPS=1 times each full-screen program.
            if detail_stamps()
                && let Some(timer) = &mut self.gpu_timer
            {
                timer.stamp(encoder, frame, program_stamp_label(stage, i));
            }
            for b in written {
                if let Some(buffer) = self.buffers.get_mut(&b) {
                    buffer.current = (buffer.current + 1) % buffer.textures.len();
                }
            }
        }
    }

    /// Draws `final` into the swapchain pass.
    pub fn draw_final(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
    ) {
        let Some(sampler_set) = self.bind_samplers(device, ProgramRef::Final, true, None) else {
            return;
        };
        let Some(program) = self.program_ref(ProgramRef::Final) else {
            return;
        };
        pass.set_pipeline(&program.pipeline);
        pass.set_bind_groups(
            0,
            &[
                program.uniform_sets[frame],
                sampler_set,
                self.empty_group,
                self.atlas_group,
            ],
        );
        self.bind_images(pass);
        pass.draw(3, 1, 0, 0);
    }

    /// Rebuilds the screen-size targets for a new swapchain extent.
    /// Eternal: why the pack's targets, images or buffers didn't fit in
    /// video memory, if one didn't since the last call; the pack can't draw
    /// and is to be turned off.
    pub fn take_alloc_failure(&mut self) -> Option<String> {
        self.first_use
            .alloc_failure
            .take()
            .or_else(|| self.images.take_alloc_failure())
            .or_else(|| self.buffer_objects.take_alloc_failure())
    }

    pub fn resize(&mut self, device: &rhi::backend::Device, extent: rhi::Extent) {
        if extent == self.extent {
            return;
        }
        self.extent = extent;
        // Eternal: a resize before the first frame drew the pack leaves the
        // old targets' layouts queued; they mustn't be recorded once freed.
        let first_use = &mut self.first_use;
        for depth in [&mut self.depth, &mut self.depth_opaque] {
            let old = std::mem::replace(depth, create_depth(device, first_use, extent));
            first_use.forget(old.handle());
            old.destroy(device);
        }
        // Eternal: remade at the new size only while distant terrain draws.
        if let Some(dh_depth) = self.dh_depth.take() {
            first_use.forget(dh_depth.handle());
            dh_depth.destroy(device);
        }
        if self.distant_depth_wanted {
            self.dh_depth = Some(create_depth(device, first_use, extent));
        }
        self.depth_key = next_depth_key();
        for buffer in self.buffers.values_mut() {
            let size = buffer.size.extent(extent);
            let mipped = buffer.mips > 1;
            buffer.mips = if mipped { mip_count(size) } else { 1 };
            for texture in &mut buffer.textures {
                let new = create_color(device, first_use, size, buffer.format, mipped);
                let old = std::mem::replace(texture, new);
                first_use.forget(old.handle());
                old.destroy(device);
            }
            buffer.current = 0;
        }
        self.previous = None;
        // Eternal: screen-relative pack images follow the screen.
        self.images.resize(device, extent);
        // The sets point at the textures just replaced.
        for program in self
            .geometry
            .values_mut()
            .chain(self.full_screen.iter_mut().flatten())
            .chain(&mut self.final_pass)
        {
            program.destroy_sampler_sets(device);
        }
        for program in self.compute.values_mut().flatten() {
            util::destroy_bind_groups(device, program.sampler_sets.drain(..).map(|(_, set)| set));
        }
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        let programs: Vec<Program> = std::mem::take(&mut self.full_screen)
            .into_iter()
            .flatten()
            .chain(self.final_pass.take())
            .chain(std::mem::take(&mut self.geometry).into_values())
            .collect();
        for mut program in programs {
            program.pipeline.destroy(device);
            if let Some(variant) = program.variant {
                variant.destroy(device);
            }
            if let Some((pre, main)) = program.cutout {
                pre.destroy(device);
                main.destroy(device);
            }
            program.layout.destroy(device);
            util::destroy_buffers(device, &mut program.uniform_buffers);
            util::destroy_bind_groups(device, program.uniform_sets.drain(..));
            program.destroy_sampler_sets(device);
            program.uniform_layout.destroy(device);
            program.sampler_layout.destroy(device);
        }
        for buffer in std::mem::take(&mut self.buffers).into_values() {
            for texture in buffer.textures {
                texture.destroy(device);
            }
        }
        if let Some(mut targets) = self.shadow_targets.take() {
            for texture in [targets.depth, targets.depth_opaque]
                .into_iter()
                .chain(targets.colors.into_values().map(|c| c.texture))
            {
                texture.destroy(device);
            }
            util::destroy_buffers(device, &mut targets.frame_buffers);
        }
        util::destroy_bind_groups(
            device,
            std::mem::take(&mut self.distant_sets)
                .into_values()
                .map(|(group, _)| group),
        );
        self.distant_layout.destroy(device);
        if let Some(dh_depth) = self.dh_depth.take() {
            dh_depth.destroy(device);
        }
        for texture in [
            &mut self.depth,
            &mut self.depth_opaque,
            &mut self.noise,
            &mut self.white,
            &mut self.zero_volume,
            &mut self.flat_normal,
            &mut self.black,
            &mut self.far_depth,
        ] {
            std::mem::take(texture).destroy(device);
        }
        for (_, _, texture) in std::mem::take(&mut self.stage_textures) {
            texture.destroy(device);
        }
        util::destroy_bind_groups(
            device,
            std::mem::take(&mut self.arena_sets)
                .into_values()
                .map(|(group, _)| group),
        );
        for program in std::mem::take(&mut self.compute).into_values().flatten() {
            program.pipeline.destroy(device);
            program.layout.destroy(device);
            let mut buffers = program.uniform_buffers;
            util::destroy_buffers(device, &mut buffers);
            util::destroy_bind_groups(device, program.uniform_sets);
            util::destroy_bind_groups(device, program.sampler_sets.into_iter().map(|(_, s)| s));
            program.uniform_layout.destroy(device);
            program.sampler_layout.destroy(device);
        }
        self.images.destroy(device);
        self.buffer_objects.destroy(device);
        self.first_use.destroy(device);
        for sampler in [
            self.nearest,
            self.linear,
            self.linear_mipped,
            self.linear_repeat,
            self.shadow,
            self.shadow_nearest,
        ] {
            sampler.destroy(device);
        }
        util::destroy_buffers(device, &mut self.frame_buffers);
        self.empty_group.destroy(device);
        self.sprite_group.destroy(device);
        if let Some(buffer) = self.block_states.take() {
            buffer.destroy(device);
        }
        self.atlas_group.destroy(device);
        self.white_group.destroy(device);
        self.empty_layout.destroy(device);
        self.sprite_layout.destroy(device);
        self.albedo_layout.destroy(device);
    }
}

/// Drawing into `texture` over what it holds.
fn attachment(
    texture: &rhi::backend::Texture,
    format: rhi::TextureFormat,
) -> rhi::backend::ColorAttachment {
    rhi::backend::ColorAttachment {
        // Eternal: level 0 of a mipmapped buffer.
        texture: texture.mip_handle(0),
        format: rhi::backend::texture_format(format),
        load: rhi::LoadOp::Load,
        store: rhi::StoreOp::Store,
    }
}

/// What buffer `index` clears to each frame: `default`, unless `settings`
/// keep it or name a colour.
fn buffer_clear(settings: &BufferSettings, index: u8, default: Clear) -> Clear {
    if settings.no_clear.contains(&index) {
        Clear::Keep
    } else {
        settings
            .clear_colors
            .get(&index)
            .map_or(default, |&color| Clear::Color(color))
    }
}

/// `PommeFrame`'s buffer for each frame in flight.
/// [`PackRenderer::block_states`]' size: a `vec4` header (x the up-face
/// shade), then a `uint` per block state the terrain vertex can name.
const BLOCK_STATES_BYTES: u64 = (16 + 4 * eternal_terrain::chunk::mesher::MAX_BLOCK_STATES) as u64;

fn create_frame_buffers(device: &rhi::backend::Device) -> Vec<rhi::backend::Buffer> {
    util::create_per_frame_host_buffers(
        device,
        size_of::<FrameUniform>() as u64,
        rhi::BufferUsages::UNIFORM,
        "pack_frame",
    )
}

/// The shadow pass's matrices.
#[derive(Clone, Copy)]
struct ShadowMatrices {
    model_view: Mat4,
    projection: Mat4,
}

/// Iris's `shadowAngle`: the sun's angle by day, the moon's by night, as a
/// fraction of a turn from sunrise.
fn shadow_angle(sun_angle_degrees: f32) -> f32 {
    let sun_angle = (sun_angle_degrees / 360.0 + 0.25).fract();
    if sun_angle <= 0.5 {
        sun_angle
    } else {
        sun_angle - 0.5
    }
}

/// Iris's `ShadowMatrices`: the world seen from the sun or moon, eye-relative,
/// snapped to `interval` blocks so the shadows don't crawl as the eye moves,
/// through an orthographic box `distance` blocks across each way.
fn shadow_matrices(settings: &ShadowSettings, shadow_angle: f32, camera: DVec3) -> ShadowMatrices {
    let sky = if shadow_angle < 0.25 {
        shadow_angle + 0.75
    } else {
        shadow_angle - 0.25
    };
    let mut model_view = Mat4::from_rotation_x(90f32.to_radians())
        * Mat4::from_rotation_z((-360.0 * sky).to_radians())
        * Mat4::from_rotation_x(settings.sun_path_rotation.to_radians());
    let interval = settings.interval;
    if interval != 0.0 {
        // Java's float `%`, which keeps the camera coordinate's sign.
        // Eternal: the remainder in f64, so far from the origin it doesn't
        // inherit the camera's f32 rounding.
        let interval = f64::from(interval);
        let snap = |c: f64| (c % interval - interval / 2.0) as f32;
        let offset = Vec3::new(snap(camera.x), snap(camera.y), snap(camera.z));
        model_view *= Mat4::from_translation(offset);
    }
    let d = settings.distance;
    // Iris's `ShadowMatrices.NEAR` and `FAR`.
    let projection = glam::camera::rh::proj::opengl::orthographic(-d, d, -d, d, -100.05, 156.0);
    ShadowMatrices {
        model_view,
        projection,
    }
}

/// A program's buffers: its directive, else the `gl_FragData` indices.
fn draw_buffers(compiled: &CompiledProgram) -> Vec<u8> {
    compiled
        .draw_buffers
        .clone()
        .unwrap_or_else(|| (0..compiled.interface.outputs.max(1) as u8).collect())
}

/// Eternal: what new targets and textures need before their first use,
/// recorded on the frame's own command buffer by [`PackRenderer::clear`],
/// the pack's first command of every frame it draws. Each of these used a
/// submit of its own, which waits on a fence and so holds the CPU until the
/// GPU has finished every frame queued before it: 5-15 ms each with a pack,
/// about 20 of them per build or resize.
///
/// The renderer's `util::TextureUploads` does the same for skins and maps;
/// the pack keeps its own so its staging is freed once the copies are done
/// rather than kept for the queue's life.
#[derive(Default)]
struct FirstUse {
    /// From `Undefined` into the layout each target rests in.
    layouts: Vec<rhi::backend::TextureTransition>,
    /// Depth targets, already in `layouts` as `DepthCopyDst`, cleared to the
    /// far plane and left `DepthRead`.
    far_depths: Vec<rhi::backend::TextureHandle>,
    /// Whole base levels, each from a staging buffer of its own.
    uploads: Vec<StagedUpload>,
    /// Staging the frame in that slot recorded copies from.
    in_flight: Vec<(usize, rhi::backend::Buffer)>,
    /// Staging no frame reads any more, freed at the next call with a
    /// device.
    idle: Vec<rhi::backend::Buffer>,
    /// The frame slot [`PackRenderer::prepare`] last began.
    frame: usize,
    /// Eternal: the first target the GPU had no memory for; a 1x1 stands
    /// in until [`PackRenderer::take_alloc_failure`] turns the pack off.
    alloc_failure: Option<String>,
}

struct StagedUpload {
    image: rhi::backend::TextureHandle,
    staging: rhi::backend::Buffer,
    width: u32,
    height: u32,
}

impl FirstUse {
    /// A sampled RGBA8 texture holding `pixels` from the next frame on.
    fn create_sampled_texture(
        &mut self,
        device: &rhi::backend::Device,
        label: &str,
        pixels: &[u8],
        width: u32,
        height: u32,
    ) -> rhi::backend::Texture {
        let texture =
            rhi::backend::Texture::new(device, &util::sampled_texture_desc(label, width, height));
        self.upload(device, texture.handle(), pixels, width, height, label);
        texture
    }

    /// `pixels` as the whole base level of `image`, never uploaded to.
    fn upload(
        &mut self,
        device: &rhi::backend::Device,
        image: rhi::backend::TextureHandle,
        pixels: &[u8],
        width: u32,
        height: u32,
        label: &str,
    ) {
        debug_assert_eq!(pixels.len(), util::rgba_len(width, height));
        let staging = rhi::backend::Buffer::with_data(
            device,
            &format!("{label}_staging"),
            pixels,
            rhi::BufferUsages::COPY_SRC,
        );
        self.uploads.push(StagedUpload {
            image,
            staging,
            width,
            height,
        });
    }

    /// `texture` is about to be destroyed before a frame set it up.
    /// Uploads are left alone: only targets are remade (resize, distant
    /// depth), and the textures uploaded to live as long as the pack.
    fn forget(&mut self, texture: rhi::backend::TextureHandle) {
        self.layouts.retain(|t| t.texture != texture);
        self.far_depths.retain(|&d| d != texture);
    }

    /// Frame `frame` began: its fence has signalled, so the copies it
    /// recorded the last time round have finished.
    fn frame_began(&mut self, frame: usize) {
        self.frame = frame;
        self.idle.extend(
            self.in_flight
                .extract_if(.., |(slot, _)| *slot == frame)
                .map(|(_, buffer)| buffer),
        );
    }

    fn free_idle(&mut self, device: &rhi::backend::Device) {
        for buffer in self.idle.drain(..) {
            buffer.destroy(device);
        }
    }

    /// Records everything queued, before any pass of this frame reads or
    /// draws into it.
    fn record(&mut self, encoder: &rhi::backend::CommandEncoder) {
        if self.layouts.is_empty() && self.uploads.is_empty() {
            return;
        }
        let uploads = std::mem::take(&mut self.uploads);
        let far_depths = std::mem::take(&mut self.far_depths);
        let first: Vec<_> = std::mem::take(&mut self.layouts)
            .into_iter()
            .chain(uploads.iter().map(|u| {
                TextureTransition::color(u.image, TextureUse::Undefined, TextureUse::CopyDst)
            }))
            .collect();
        encoder.transition_textures(&first);
        for &depth in &far_depths {
            encoder.clear_depth(depth, 1.0);
        }
        for upload in &uploads {
            encoder.copy_buffer_to_texture(
                upload.staging.handle(),
                upload.image,
                &[rhi::TexelCopy {
                    buffer_offset: 0,
                    mip_level: 0,
                    layer: 0,
                    origin: [0, 0],
                    width: upload.width,
                    height: upload.height,
                }],
            );
        }
        let then: Vec<_> = far_depths
            .iter()
            .map(|&d| TextureTransition::color(d, TextureUse::DepthCopyDst, TextureUse::DepthRead))
            .chain(uploads.iter().map(|u| {
                TextureTransition::color(u.image, TextureUse::CopyDst, TextureUse::ShaderRead)
            }))
            .collect();
        if !then.is_empty() {
            encoder.transition_textures(&then);
        }
        let frame = self.frame;
        self.in_flight
            .extend(uploads.into_iter().map(|u| (frame, u.staging)));
    }

    /// Frees every staging buffer, once the GPU is done with the pack.
    fn destroy(&mut self, device: &rhi::backend::Device) {
        self.layouts.clear();
        self.far_depths.clear();
        let staging = self
            .uploads
            .drain(..)
            .map(|u| u.staging)
            .chain(self.in_flight.drain(..).map(|(_, buffer)| buffer))
            .chain(self.idle.drain(..));
        for buffer in staging {
            buffer.destroy(device);
        }
    }
}

/// A render target that can also be sampled, moved into `layout` by the
/// next frame's [`PackRenderer::clear`].
fn create_target(
    device: &rhi::backend::Device,
    first_use: &mut FirstUse,
    label: &str,
    extent: rhi::Extent,
    format: rhi::TextureFormat,
    layout: TextureUse,
) -> rhi::backend::Texture {
    create_target_mips(device, first_use, label, extent, format, layout, 1)
}

fn create_target_mips(
    device: &rhi::backend::Device,
    first_use: &mut FirstUse,
    label: &str,
    extent: rhi::Extent,
    format: rhi::TextureFormat,
    layout: TextureUse,
    mips: u32,
) -> rhi::backend::Texture {
    let desc = |label, width, height, mips| rhi::TextureDesc {
        mip_levels: mips,
        ..rhi::TextureDesc::new(
            label,
            width,
            height,
            format,
            rhi::TextureUsages::RENDER_ATTACHMENT
                | rhi::TextureUsages::TEXTURE_BINDING
                | rhi::TextureUsages::COPY_SRC
                | rhi::TextureUsages::COPY_DST,
        )
    };
    // Eternal: a GPU short of memory gets a 1x1 stand-in and the pack is
    // turned off, rather than the game ending.
    let (texture, mips) = match rhi::backend::Texture::try_new(
        device,
        &desc(label, extent.width, extent.height, mips),
    ) {
        Ok(texture) => (texture, mips),
        Err(error) => {
            first_use.alloc_failure.get_or_insert(error);
            (
                rhi::backend::Texture::new(device, &desc("pack_stand_in", 1, 1, 1)),
                1,
            )
        }
    };
    first_use.layouts.push(TextureTransition {
        range: rhi::TextureRange {
            mips,
            ..rhi::TextureRange::BASE
        },
        ..TextureTransition::color(texture.handle(), TextureUse::Undefined, layout)
    });
    texture
}

/// `transitions` undone, in the same order.
fn reversed(
    transitions: &[rhi::backend::TextureTransition],
) -> Vec<rhi::backend::TextureTransition> {
    transitions
        .iter()
        .map(|t| TextureTransition {
            from: t.to,
            to: t.from,
            ..*t
        })
        .collect()
}

/// Eternal: `<prefix>.<name>` for colortex `index` in `shaders.properties`,
/// by its `colortexN` name or its legacy one.
fn buffer_property<'a>(pack: &'a ShaderPack, prefix: &str, index: u8) -> Option<&'a str> {
    const LEGACY: [&str; 8] = [
        "gcolor",
        "gdepth",
        "gnormal",
        "composite",
        "gaux1",
        "gaux2",
        "gaux3",
        "gaux4",
    ];
    pack.property(&format!("{prefix}.colortex{index}"))
        .or_else(|| {
            LEGACY
                .get(index as usize)
                .and_then(|name| pack.property(&format!("{prefix}.{name}")))
        })
}

fn create_color(
    device: &rhi::backend::Device,
    first_use: &mut FirstUse,
    extent: rhi::Extent,
    format: rhi::TextureFormat,
    mipped: bool,
) -> rhi::backend::Texture {
    let mips = if mipped { mip_count(extent) } else { 1 };
    create_target_mips(
        device,
        first_use,
        "pack_colortex",
        extent,
        format,
        TextureUse::ShaderRead,
        mips,
    )
}

/// Eternal: fills levels 1.. of `texture` from level 0 by halving blits;
/// every level is [`TextureUse::ShaderRead`] before and after.
fn make_mips(
    encoder: &rhi::backend::CommandEncoder,
    texture: &rhi::backend::Texture,
    extent: rhi::Extent,
    mips: u32,
) {
    let handle = texture.handle();
    let levels = |first_mip, mips, from, to| TextureTransition {
        range: rhi::TextureRange {
            first_mip,
            mips,
            ..rhi::TextureRange::BASE
        },
        ..TextureTransition::color(handle, from, to)
    };
    encoder.transition_textures(&[
        levels(0, 1, TextureUse::ShaderRead, TextureUse::CopySrc),
        levels(1, mips - 1, TextureUse::ShaderRead, TextureUse::CopyDst),
    ]);
    let size = |level: u32| {
        [
            (extent.width >> level).max(1),
            (extent.height >> level).max(1),
        ]
    };
    for level in 1..mips {
        encoder.blit(
            handle,
            handle,
            &rhi::Blit {
                src_level: level - 1,
                src_size: size(level - 1),
                dst_level: level,
                dst_size: size(level),
                layers: 1,
            },
        );
        encoder.transition_textures(&[levels(level, 1, TextureUse::CopyDst, TextureUse::CopySrc)]);
    }
    encoder.transition_textures(&[levels(0, mips, TextureUse::CopySrc, TextureUse::ShaderRead)]);
}

/// Eternal: program SPIR-V and source freed since the last pack build.
static FREED_BYTES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Eternal: a full mip chain's levels for `extent`.
fn mip_count(extent: rhi::Extent) -> u32 {
    32 - extent.width.max(extent.height).max(1).leading_zeros()
}

/// Eternal: the colortex indices `text` sets `<buffer>MipmapEnabled = true`
/// for (Iris reads the `const` in comments too).
fn mipmapped_buffers(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.split("const bool ").nth(1) else {
            continue;
        };
        let Some((name, value)) = rest.split_once('=') else {
            continue;
        };
        let Some(buffer) = name.trim().strip_suffix("MipmapEnabled") else {
            continue;
        };
        if value.trim_start().starts_with("true")
            && let Some(index) = buffer_index(buffer)
            && !out.contains(&index)
        {
            out.push(index);
        }
    }
    out
}

fn create_depth(
    device: &rhi::backend::Device,
    first_use: &mut FirstUse,
    extent: rhi::Extent,
) -> rhi::backend::Texture {
    create_target(
        device,
        first_use,
        "pack_depth",
        extent,
        rhi::TextureFormat::Depth32Float,
        TextureUse::DepthRead,
    )
}

/// A depth texture at the far plane, standing in for shadow maps: every
/// comparison passes, so nothing is in shadow.
fn create_far_depth(
    device: &rhi::backend::Device,
    first_use: &mut FirstUse,
) -> rhi::backend::Texture {
    let one = rhi::Extent {
        width: 1,
        height: 1,
    };
    let texture = create_target(
        device,
        first_use,
        "pack_far_depth",
        one,
        rhi::TextureFormat::Depth32Float,
        TextureUse::DepthCopyDst,
    );
    first_use.far_depths.push(texture.handle());
    texture
}

/// Eternal: see [`PackRenderer::zero_volume`].
fn create_zero_volume(
    device: &rhi::backend::Device,
    first_use: &mut FirstUse,
) -> rhi::backend::Texture {
    let mut desc = util::sampled_texture_desc("pack_zero_volume", 1, 1);
    desc.dimension = rhi::TextureViewDimension::D3;
    let texture = rhi::backend::Texture::new(device, &desc);
    first_use.upload(device, texture.handle(), &[0; 4], 1, 1, "pack_zero_volume");
    texture
}

fn create_white(device: &rhi::backend::Device, first_use: &mut FirstUse) -> rhi::backend::Texture {
    first_use.create_sampled_texture(device, "pack_white", &[255; 4], 1, 1)
}

/// Iris's default `noisetex`: 256² of random RGB.
fn create_noise(device: &rhi::backend::Device, first_use: &mut FirstUse) -> rhi::backend::Texture {
    let mut rng = fastrand::Rng::with_seed(0x5eed);
    let pixels: Vec<u8> = (0..256 * 256 * 4)
        .map(|i| if i % 4 == 3 { 255 } else { rng.u8(..) })
        .collect();
    first_use.create_sampled_texture(device, "pack_noise", &pixels, 256, 256)
}

/// Eternal: a pack's own image as a sampled texture.
fn upload_pack_image(
    device: &rhi::backend::Device,
    first_use: &mut FirstUse,
    label: &str,
    image: &eternal_shaderpack::custom_textures::PackImage,
) -> rhi::backend::Texture {
    first_use.create_sampled_texture(device, label, &image.rgba, image.width, image.height)
}

/// The frame counters the time uniforms read.
struct Timing {
    frame_counter: u32,
    /// `frameTimeCounter`: seconds since the pack loaded, wrapping hourly.
    time_counter: f32,
    /// Seconds since the last frame.
    frame_time: f32,
}

/// Last frame's camera, for the `previous*` uniforms.
#[derive(Clone, Copy)]
struct Previous {
    view: Mat4,
    projection: Mat4,
    camera: DVec3,
}

/// A frame's values for Iris's uniforms, by name.
struct UniformValues {
    values: BTreeMap<&'static str, Value>,
    biome_names: Arc<[String]>,
}

/// Iris's precipitation and biome-category constants.
const CONSTANTS: &[(&str, i32)] = &[
    ("PPT_NONE", 0),
    ("PPT_RAIN", 1),
    ("PPT_SNOW", 2),
    ("CAT_NONE", 0),
    ("CAT_TAIGA", 1),
    ("CAT_EXTREME_HILLS", 2),
    ("CAT_JUNGLE", 3),
    ("CAT_MESA", 4),
    ("CAT_PLAINS", 5),
    ("CAT_SAVANNA", 6),
    ("CAT_ICY", 7),
    ("CAT_THE_END", 8),
    ("CAT_BEACH", 9),
    ("CAT_FOREST", 10),
    ("CAT_OCEAN", 11),
    ("CAT_DESERT", 12),
    ("CAT_RIVER", 13),
    ("CAT_SWAMP", 14),
    ("CAT_MUSHROOM", 15),
    ("CAT_NETHER", 16),
    ("CAT_MOUNTAIN", 17),
    ("CAT_UNDERGROUND", 18),
];

impl UniformValues {
    fn new(
        data: &PackFrame,
        previous: Previous,
        shadow: ShadowMatrices,
        sun_path_rotation: f32,
        extent: rhi::Extent,
        timing: Timing,
        eye_brightness_smooth: [f32; 2],
    ) -> Self {
        let sky_angle = data.sun_angle_degrees / 360.0;
        // Iris's `CelestialUniforms`: the sun 100 blocks up the celestial
        // rotation, in view space.
        let celestial = celestial_pose(data.sun_angle_degrees, sun_path_rotation);
        let sun = (data.view * celestial * Vec4::new(0.0, 100.0, 0.0, 0.0)).truncate();
        let moon = (data.view * celestial * Vec4::new(0.0, -100.0, 0.0, 0.0)).truncate();
        let up = (data.view * Vec4::new(0.0, 100.0, 0.0, 0.0)).truncate();
        let sun_angle = (sky_angle + 0.25).fract();
        let day = sun_angle <= 0.5;
        let camera = data.camera;
        let camera_fract = (camera - camera.floor()).as_vec3();
        let previous_fract = (previous.camera - previous.camera.floor()).as_vec3();
        let (w, h) = (extent.width as f32, extent.height as f32);
        let mut values = BTreeMap::new();
        let mut set = |name: &'static str, value| {
            values.insert(name, value);
        };
        set("gbufferModelView", Value::Mat4(data.view));
        set("gbufferModelViewInverse", Value::Mat4(data.view.inverse()));
        set("gbufferProjection", Value::Mat4(data.projection));
        set(
            "gbufferProjectionInverse",
            Value::Mat4(data.projection.inverse()),
        );
        set("gbufferPreviousModelView", Value::Mat4(previous.view));
        set(
            "gbufferPreviousProjection",
            Value::Mat4(previous.projection),
        );
        set("cameraPosition", Value::Vec3(camera.as_vec3()));
        set("cameraPositionFract", Value::Vec3(camera_fract));
        set("cameraPositionInt", Value::Vec3(camera.floor().as_vec3()));
        set(
            "previousCameraPosition",
            Value::Vec3(previous.camera.as_vec3()),
        );
        set("previousCameraPositionFract", Value::Vec3(previous_fract));
        set("sunPosition", Value::Vec3(sun));
        set("moonPosition", Value::Vec3(moon));
        set(
            "shadowLightPosition",
            Value::Vec3(if day { sun } else { moon }),
        );
        set("upPosition", Value::Vec3(up));
        set("sunAngle", Value::Float(sun_angle));
        set(
            "shadowAngle",
            Value::Float(shadow_angle(data.sun_angle_degrees)),
        );
        set("worldTime", Value::Int((data.day_time % 24000) as i32));
        set("worldDay", Value::Int((data.day_time / 24000) as i32));
        set("moonPhase", Value::Int(i32::from(data.moon_phase)));
        set(
            "frameCounter",
            Value::Int((timing.frame_counter % 720_720) as i32),
        );
        set("frameTimeCounter", Value::Float(timing.time_counter));
        set("frameTime", Value::Float(timing.frame_time));
        set("rainStrength", Value::Float(data.rain));
        set("wetness", Value::Float(data.rain));
        set("viewWidth", Value::Float(w));
        set("viewHeight", Value::Float(h));
        set("aspectRatio", Value::Float(w / h.max(1.0)));
        set("near", Value::Float(data.near));
        set("far", Value::Float(data.far));
        // Eternal: Distant Horizons' uniforms; without distant terrain the
        // chunks' own, so a pack's distant code paths change nothing.
        let distant = data.distant.unwrap_or(PackDistant {
            projection: data.projection,
            near: data.near,
            far: data.far,
            render_distance: data.far,
        });
        set("dhProjection", Value::Mat4(distant.projection));
        set(
            "dhProjectionInverse",
            Value::Mat4(distant.projection.inverse()),
        );
        set("dhPreviousProjection", Value::Mat4(distant.projection));
        set("dhNearPlane", Value::Float(distant.near));
        set("dhFarPlane", Value::Float(distant.far));
        set(
            "dhRenderDistance",
            Value::Int(distant.render_distance as i32),
        );
        set("fogColor", Value::Vec3(data.fog_color));
        set("skyColor", Value::Vec3(data.sky_color));
        set("fogStart", Value::Float(data.fog[0]));
        set("fogEnd", Value::Float(data.fog[1]));
        set(
            "eyeBrightness",
            Value::IVec2(IVec2::from_array(data.eye_light.map(|l| l as i32))),
        );
        set(
            "eyeBrightnessSmooth",
            Value::IVec2(IVec2::from_array(
                eye_brightness_smooth.map(|l| l.round() as i32),
            )),
        );
        set("isEyeInWater", Value::Int(data.eye_in_water));
        set("blindness", Value::Float(data.world.blindness));
        set("eyeAltitude", Value::Float(camera.y as f32));
        // Eternal: Complementary's volumetric clouds sit at `cloudHeight`.
        set("cloudHeight", Value::Float(data.cloud_height));
        set("eyePosition", Value::Vec3(camera.as_vec3()));
        set("relativeEyePosition", Value::Vec3(glam::Vec3::ZERO));
        set(
            "previousCameraPositionInt",
            Value::Vec3(previous.camera.floor().as_vec3()),
        );
        set("biome", Value::Int(data.world.biome));
        // TODO: Iris's biome categories, from the biome tags.
        set("biome_category", Value::Int(0));
        set("biome_precipitation", Value::Int(data.world.precipitation));
        set("temperature", Value::Float(data.world.temperature));
        set("rainfall", Value::Float(data.world.rainfall));
        set("darknessFactor", Value::Float(data.darkness));
        set("nightVision", Value::Float(data.night_vision));
        set("screenBrightness", Value::Float(data.screen_brightness));
        set("heldBlockLightValue", Value::Int(0));
        set("heldBlockLightValue2", Value::Int(0));
        set(
            "atlasSize",
            Value::IVec2(IVec2::new(
                data.atlas_size[0] as i32,
                data.atlas_size[1] as i32,
            )),
        );
        set("gtexture", Value::Int(0));
        set("shadowModelView", Value::Mat4(shadow.model_view));
        set(
            "shadowModelViewInverse",
            Value::Mat4(shadow.model_view.inverse()),
        );
        set("shadowProjection", Value::Mat4(shadow.projection));
        set(
            "shadowProjectionInverse",
            Value::Mat4(shadow.projection.inverse()),
        );
        Self {
            values,
            biome_names: Arc::clone(&data.world.biome_names),
        }
    }

    /// These values with `gbufferProjection` and its inverse (and the
    /// previous frame's) swapped for distant terrain's.
    fn with_distant_projection(&self) -> Self {
        let mut values = self.values.clone();
        for (to, from) in [
            ("gbufferProjection", "dhProjection"),
            ("gbufferProjectionInverse", "dhProjectionInverse"),
            ("gbufferPreviousProjection", "dhPreviousProjection"),
        ] {
            if let Some(v) = self.values.get(from) {
                values.insert(to, *v);
            }
        }
        Self {
            values,
            biome_names: Arc::clone(&self.biome_names),
        }
    }

    /// A built-in uniform or constant, by name.
    fn get(&self, name: &str) -> Option<Value> {
        if let Some(value) = self.values.get(name) {
            return Some(*value);
        }
        if let Some(biome) = name.strip_prefix("BIOME_") {
            let id = self.biome_names.iter().position(|n| {
                n.rsplit(':')
                    .next()
                    .is_some_and(|path| path.eq_ignore_ascii_case(biome))
            })?;
            return Some(Value::Int(id as i32));
        }
        CONSTANTS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| Value::Int(*v))
    }

    /// `compiled`'s uniforms block, std140, from the values it declares:
    /// the pack's custom uniforms first, then the built-in ones. Eternal:
    /// into `bytes`, with the custom ones' slots found once (`slots`), where
    /// every uniform was a fresh list and a scan of the custom ones by name,
    /// for every program every frame.
    fn block(
        &self,
        interface: &Translated,
        custom: &CustomUniforms,
        slots: &mut Option<Vec<Option<u32>>>,
        bytes: &mut Vec<u8>,
    ) {
        let slots = slots.get_or_insert_with(|| {
            interface
                .uniforms
                .iter()
                .map(|u| custom.slot(&u.name).map(|s| s as u32))
                .collect()
        });
        bytes.clear();
        bytes.resize(interface.uniform_size as usize, 0);
        for (uniform, slot) in interface.uniforms.iter().zip(slots.iter()) {
            let custom_value = slot.and_then(|s| custom.value(s as usize));
            let Some(value) = custom_value.or_else(|| self.get(&uniform.name)) else {
                continue;
            };
            let at = uniform.offset as usize;
            let mut put = |data: &[u8]| {
                if at < bytes.len() {
                    let end = (at + data.len()).min(bytes.len());
                    bytes[at..end].copy_from_slice(&data[..end - at]);
                }
            };
            let components = |n: usize| value.components().map(|(c, _)| (c.to_array(), n));
            match (uniform.ty, value) {
                (UniformType::Mat4, Value::Mat4(m)) => {
                    put(bytemuck::cast_slice(&m.to_cols_array()));
                }
                (UniformType::Float, _) => put(&value.as_f32().to_le_bytes()),
                (UniformType::Int | UniformType::Bool, _) => put(&value.as_i32().to_le_bytes()),
                (UniformType::UInt, _) => put(&(value.as_i32() as u32).to_le_bytes()),
                (UniformType::Vec2 | UniformType::Vec3 | UniformType::Vec4, _) => {
                    let n = match uniform.ty {
                        UniformType::Vec2 => 2,
                        UniformType::Vec3 => 3,
                        _ => 4,
                    };
                    if let Some((floats, n)) = components(n) {
                        put(bytemuck::cast_slice(&floats[..n]));
                    }
                }
                (UniformType::IVec2 | UniformType::IVec3 | UniformType::IVec4, _) => {
                    let n = match uniform.ty {
                        UniformType::IVec2 => 2,
                        UniformType::IVec3 => 3,
                        _ => 4,
                    };
                    if let Some((floats, n)) = components(n) {
                        let ints = floats.map(|v| v as i32);
                        put(bytemuck::cast_slice(&ints[..n]));
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mipmap_enabled_buffers_are_read_from_the_program() {
        let text = "/*\nconst bool colortex0MipmapEnabled = true;\n*/\n\
                    const bool gaux2MipmapEnabled = true;\n\
                    const bool colortex3MipmapEnabled = false;\n";
        assert_eq!(super::mipmapped_buffers(text), vec![0, 5]);
        assert_eq!(
            super::mip_count(rhi::Extent {
                width: 3840,
                height: 2160
            }),
            12
        );
    }

    #[test]
    fn buffer_sizes_and_program_scales_read_like_iris() {
        use super::{BufferSize, program_scale};
        let screen = rhi::Extent {
            width: 3840,
            height: 2160,
        };
        assert_eq!(BufferSize::parse(None), BufferSize::Screen);
        assert_eq!(
            BufferSize::parse(Some("0.5 0.5")).extent(screen).width,
            1920
        );
        assert_eq!(
            BufferSize::parse(Some("0.5 0.5")).extent(screen).height,
            1080
        );
        assert_eq!(
            BufferSize::parse(Some("256 128")),
            BufferSize::Absolute(256, 128)
        );
        assert_eq!(
            BufferSize::parse(Some("REFLECTION_RES REFLECTION_RES")),
            BufferSize::Screen
        );
        assert_eq!(program_scale(Some("0.4")), Some([0.4, 0.0, 0.0]));
        assert_eq!(program_scale(Some("0.5 0.5 0.0")), Some([0.5, 0.5, 0.0]));
        assert_eq!(program_scale(Some("1.0")), None);
        assert_eq!(program_scale(None), None);
    }

    use super::*;

    #[test]
    fn a_sampler_set_is_made_once_per_set_of_bindings() {
        use rhi::backend::{BindGroup, BindingResource, TextureHandle};
        let bindings =
            |binding| vec![(binding, BindingResource::Texture(TextureHandle::default()))];
        let mut sets = Vec::new();
        let mut made = 0;
        for binding in [0, 1, 0, 1, 0] {
            cached_set(&mut sets, bindings(binding), |_| {
                made += 1;
                BindGroup::default()
            });
        }
        assert_eq!(made, 2);
        assert_eq!(sets.len(), 2);
    }

    fn close(a: Vec3, b: Vec3) {
        assert!(a.abs_diff_eq(b, 1e-4), "{a} != {b}");
    }

    #[test]
    fn entities_cast_with_their_own_program_or_shadow() {
        let pack = ShaderPack::for_test(
            &[
                "shadow.vsh",
                "shadow.fsh",
                "shadow_block.vsh",
                "shadow_block.fsh",
            ],
            &[],
        );
        let path = |g: PackGeometry| {
            g.source(&pack, "minecraft:overworld")
                .unwrap()
                .unwrap()
                .path
        };
        assert_eq!(path(PackGeometry::ShadowEntities), "shadow");
        assert_eq!(path(PackGeometry::ShadowBlockEntities), "shadow_block");
        assert_eq!(path(PackGeometry::ShadowTerrain), "shadow");
        assert_eq!(PackGeometry::ShadowEntities.vertices(), Geometry::Entity);
    }

    #[test]
    fn shadow_casters_follow_the_properties() {
        let casters = |properties| ShadowCasters::read(&ShaderPack::for_test(&[], properties));
        let iris = casters(&[]);
        assert!(iris.casts(PackShadow::Entity) && iris.casts(PackShadow::FirstPersonPlayer));
        assert!(!iris.casts(PackShadow::Spectator));
        assert!(iris.draws(PackGeometry::ShadowBlockEntities));

        let player = casters(&[("shadowEntities", "false"), ("shadowPlayer", "true")]);
        assert!(!player.casts(PackShadow::Entity) && player.casts(PackShadow::Player));
        let none = casters(&[
            ("shadowEntities", "false"),
            ("shadowBlockEntities", "false"),
        ]);
        assert!(!none.draws(PackGeometry::ShadowEntities));
        assert!(!none.draws(PackGeometry::ShadowBlockEntities));
    }

    #[test]
    fn noon_shadows_look_straight_down() {
        let settings = ShadowSettings {
            interval: 0.0,
            ..ShadowSettings::default()
        };
        let noon = shadow_angle(0.0);
        assert_eq!(noon, 0.25);
        let m = shadow_matrices(&settings, noon, DVec3::ZERO);
        // Up faces the light, along the view's +z.
        close(m.model_view.transform_vector3(Vec3::Y), Vec3::Z);
        close(
            m.projection
                .project_point3(Vec3::new(settings.distance, 0.0, 0.0)),
            Vec3::new(1.0, 0.0, m.projection.project_point3(Vec3::ZERO).z),
        );
        // Night swaps in the moon, half a turn round.
        assert_eq!(shadow_angle(180.0), 0.25);
    }

    #[test]
    fn shadow_snap_keeps_its_precision_far_out() {
        let settings = ShadowSettings::default();
        let far = shadow_matrices(&settings, 0.25, DVec3::new(30000.37, 64.0, -9000.61));
        let near = shadow_matrices(&settings, 0.25, DVec3::new(0.37, 64.0, -0.61));
        // 30000.37 % 2 == 0.37 and -9000.61 % 2 == -0.61, to f32 precision.
        close(
            far.model_view.transform_point3(Vec3::ZERO),
            near.model_view.transform_point3(Vec3::ZERO),
        );
    }

    #[test]
    fn shadows_snap_to_the_interval() {
        let settings = ShadowSettings::default();
        let m = shadow_matrices(&settings, 0.25, DVec3::new(5.3, 0.0, -0.5));
        // Java's `%` keeps the sign: (5.3 % 2 - 1, 0 % 2 - 1, -0.5 % 2 - 1).
        let offset = Vec3::new(0.3, -1.0, -1.5);
        close(
            m.model_view.transform_point3(Vec3::ZERO),
            Mat4::from_rotation_x(90f32.to_radians()).transform_point3(offset),
        );
    }
}

/// Iris's `shadow.culling`: `true` (the default) culls the shadow pass
/// against the camera's view too; `false`, `distance` and `reversed` keep
/// everything the shadow camera sees (`reversed` is drawn as `false`).
fn shadow_view_cull(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("false" | "distance" | "reversed")
    )
}

#[cfg(test)]
mod shadow_culling_tests {
    #[test]
    fn reads_shadow_culling() {
        assert!(super::shadow_view_cull(None));
        assert!(super::shadow_view_cull(Some("true")));
        assert!(!super::shadow_view_cull(Some("false")));
        assert!(!super::shadow_view_cull(Some(" distance")));
        assert!(!super::shadow_view_cull(Some("reversed")));
    }
}
