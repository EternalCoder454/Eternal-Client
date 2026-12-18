use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use eternal_bake::model::TextureId;
use eternal_bake::render_assets::{BlockRenderAssets, LoadProgress, LoadStage};
use eternal_resources::assets::AssetId;
use eternal_resources::managers::ResourceManager;
use eternal_resources::{ResourceContent, ResourceId};
use eternal_rhi as rhi;
use eternal_world::block::FluidModel;

use crate::{packing, util};

#[derive(Debug, Clone, Copy)]
pub struct AtlasRegion {
    /// Exact normalized bounds of the sprite's level-0 content rectangle.
    /// Vanilla addresses the full sprite; shrinking these bounds distorts a
    /// block's first/last texel columns and makes adjacent faces disagree.
    pub u_min: f32,
    pub v_min: f32,
    pub u_max: f32,
    pub v_max: f32,
    /// Exact level-0 content rectangle `(x, y, width, height)` in atlas texels,
    /// which avoids the boundary rounding that motivated the old terrain inset.
    pub pixel_rect: [u32; 4],
    /// Index into the atlas's sprite-rectangle buffer, which terrain vertices
    /// carry instead of the rectangle itself. Index 0 is the missing tile.
    pub sprite: u16,
    /// Every level-0 texel is fully opaque (alpha 255), so quads using this
    /// sprite can render in the no-discard solid pass (early-Z). Sprites with
    /// any transparent texel are cutout and stay in the discard pass.
    pub opaque: bool,
    /// Some texel has an alpha strictly between 0 and 255. Vanilla
    /// `NativeImage.computeTransparency` routes such sprites to the
    /// translucent item sheet rather than the cutout one.
    pub translucent: bool,
}

impl AtlasRegion {
    /// A one-texel, fully opaque sprite spanning the whole atlas.
    pub const UNIT: Self = Self {
        u_min: 0.0,
        v_min: 0.0,
        u_max: 1.0,
        v_max: 1.0,
        pixel_rect: [0, 0, 1, 1],
        sprite: 0,
        opaque: true,
        translucent: false,
    };
}

/// A block sprite's first frame, level 0.
#[derive(Clone)]
pub struct SpritePixels {
    pub width: u32,
    pub height: u32,
    /// RGBA, row by row from the top.
    pub rgba: Arc<[u8]>,
    /// Mipped as `dark_cutout`, which leaves transparent texels black.
    pub dark_cutout: bool,
}

impl SpritePixels {
    /// Eternal: distant terrain bakes every face at
    /// [`MODEL_TEXTURE_SIZE`](crate::distant::bakery::MODEL_TEXTURE_SIZE)
    /// texels with nearest sampling, so an HD sprite is kept only at that
    /// size: the texel each face texel's centre lands on, as the full sprite
    /// gives it. A 512x pack's thousand block sprites were 1 GB here.
    pub fn for_distant(rgba: &[u8], width: u32, height: u32, dark_cutout: bool) -> Self {
        let side = crate::distant::bakery::MODEL_TEXTURE_SIZE as u32;
        let (w, h) = (width.min(side), height.min(side));
        let rgba: Arc<[u8]> = if (w, h) == (width, height) {
            rgba[..util::rgba_len(width, height)].into()
        } else {
            let mut out = Vec::with_capacity(util::rgba_len(w, h));
            for y in 0..h {
                let sy = (2 * y + 1) * height / (2 * h);
                for x in 0..w {
                    let sx = (2 * x + 1) * width / (2 * w);
                    let at = ((sy * width + sx) * 4) as usize;
                    out.extend_from_slice(&rgba[at..at + 4]);
                }
            }
            out.into()
        };
        Self {
            width: w,
            height: h,
            rgba,
            dark_cutout,
        }
    }
}

#[derive(Clone)]
pub struct AtlasUVMap {
    regions: HashMap<String, AtlasRegion>,
    /// `regions` by `TextureId`, for the ids interned before the atlas was
    /// built; later ones fall back to the name lookup.
    by_texture: Vec<AtlasRegion>,
    sprite_alpha_masks: HashMap<String, SpriteAlphaMask>,
    /// Each block sprite's pixels, which distant terrain bakes its models
    /// from.
    sprite_pixels: HashMap<String, SpritePixels>,
    /// Level-0 rectangles by sprite index, as `(x, y, width, height)`.
    rects: Vec<[u32; 4]>,
    missing: AtlasRegion,
    /// Eternal: connected textures' rules and tiles.
    ctm: Arc<super::ctm::CtmTable>,
    /// Eternal: Better Grass's textures and block classes.
    better_grass: Arc<super::better_grass::BetterGrassTable>,
    /// Eternal: by a leaves sprite's index, its opaque copy (`<name>#solid`)
    /// for Fast leaves, whose see-through texels a shader pack would
    /// otherwise draw clear.
    solid_variants: Arc<HashMap<u16, AtlasRegion>>,
}

impl AtlasUVMap {
    fn new(
        regions: HashMap<String, AtlasRegion>,
        sprite_alpha_masks: HashMap<String, SpriteAlphaMask>,
        sprite_pixels: HashMap<String, SpritePixels>,
        rects: Vec<[u32; 4]>,
        missing: AtlasRegion,
    ) -> Self {
        let by_texture = TextureId::all_names()
            .into_iter()
            .map(|name| regions.get(name).copied().unwrap_or(missing))
            .collect();
        Self {
            regions,
            by_texture,
            sprite_alpha_masks,
            sprite_pixels,
            rects,
            missing,
            ctm: Arc::default(),
            better_grass: Arc::default(),
            solid_variants: Arc::default(),
        }
    }

    /// Eternal: Better Grass, which the mesher reads per block.
    #[inline]
    pub fn better_grass(&self) -> &super::better_grass::BetterGrassTable {
        &self.better_grass
    }

    /// Eternal: connected textures' rules, which the mesher reads per block.
    #[inline]
    pub fn ctm(&self) -> &super::ctm::CtmTable {
        &self.ctm
    }

    /// Eternal: the opaque copies of leaves sprites, by the sprite's index.
    pub fn solid_variants(&self) -> Arc<HashMap<u16, AtlasRegion>> {
        Arc::clone(&self.solid_variants)
    }

    pub fn get_region(&self, name: &str) -> AtlasRegion {
        self.regions.get(name).copied().unwrap_or(self.missing)
    }

    pub fn region(&self, texture: TextureId) -> AtlasRegion {
        self.by_texture
            .get(texture.index())
            .copied()
            .unwrap_or_else(|| self.get_region(texture.name()))
    }

    pub fn has_region(&self, name: &str) -> bool {
        self.regions.contains_key(name)
    }

    pub fn missing_region(&self) -> AtlasRegion {
        self.missing
    }

    pub fn sprite_alpha_mask(&self, name: &str) -> Option<&SpriteAlphaMask> {
        self.sprite_alpha_masks.get(name)
    }

    pub fn sprite_pixels(&self, name: &str) -> Option<&SpritePixels> {
        self.sprite_pixels.get(name)
    }

    /// Each sprite's texture name, by sprite index.
    #[cfg(feature = "cpu-bench")]
    pub fn sprite_names(&self) -> HashMap<u16, &str> {
        self.regions
            .iter()
            .map(|(name, region)| (region.sprite, name.as_str()))
            .collect()
    }
}

/// Vanilla 26.2 `atlases/blocks.json`, the only atlas built with mipmaps.
/// Block keys are bare names here; the three entity sprites are listed as is.
fn uses_block_atlas_mip_chain(key: &str) -> bool {
    let path = AssetId::parse(key).path;
    !path.contains('/')
        || path.starts_with("block/")
        || path.starts_with("entity/conduit/")
        || path == "entity/bell/bell_body"
        || path == "entity/enchantment/enchanting_table_book"
}

pub fn atlas_resource_id(key: &str) -> Option<ResourceId> {
    if key.contains(':') {
        return AssetId::parse(key).resource_id("textures", ".png").ok();
    }
    if key.starts_with("item/") || key.starts_with("entity/") || key.starts_with("particle/") {
        ResourceId::from_parts("minecraft", &format!("textures/{key}.png")).ok()
    } else {
        ResourceId::from_parts("minecraft", &format!("textures/block/{key}.png")).ok()
    }
}

pub struct TextureAtlas {
    pub texture: rhi::backend::Texture,
    pub sampler: rhi::backend::Sampler,
    /// Storage buffer of `uvec4` level-0 sprite rectangles, indexed by
    /// `AtlasRegion::sprite`; the terrain shaders resolve sprite UVs inside it.
    pub sprite_rects: rhi::backend::Buffer,
    pub uv_map: AtlasUVMap,
    /// Width, in texels.
    pub size: u32,
    /// Eternal: height, in texels: only the rows sprites were packed into,
    /// where vanilla keeps the atlas square.
    pub height: u32,
    mip_levels: u32,
    animated: Vec<AnimatedSprite>,
    /// A tick ran since the last upload; vanilla only draws after a tick.
    animation_ticked: bool,
    /// Eternal: frames since the last tick's upload, and how many the one
    /// before took, to spread the next tick's mixing over.
    frames_since_tick: u32,
    frames_per_tick: u32,
    /// Eternal: the interpolated sprite [`Self::premix_step`] works on next.
    premix_at: usize,
    /// Eternal: sprites a tick left to upload, and how many levels go up
    /// per frame. Each level is a copy region, and recording a few hundred
    /// cost RADV 0.2-0.3 ms: a tick's frame was among the slowest 1%.
    upload_queue: std::collections::VecDeque<usize>,
    uploads_per_frame: usize,
    /// Per frame in flight, room for every animated sprite's levels at once;
    /// empty when nothing animates.
    animation_staging: Vec<rhi::backend::Buffer>,
    /// Eternal: the frames of sprites shown without mixing, in video memory.
    frame_bank: Option<FrameBank>,
    /// Eternal: resource packs' custom animations of block-atlas sprites.
    custom_anim: Vec<crate::custom_anim::Target>,
    /// Eternal: LabPBR normal (`_n`) and specular (`_s`) atlases with the
    /// colour atlas's layout, when a resource pack has any of those files and
    /// a shader pack is selected.
    pub pbr: Option<[rhi::backend::Texture; 2]>,
    /// Eternal: where the resource packs' `_n` / `_s` images go, kept so
    /// [`Self::ensure_pbr`] can draw the atlases after the build.
    pbr_plan: Option<PbrPlan>,
}

const MISSING_TILE: u32 = 16;

/// Eternal: LabPBR's values where a sprite has no `_n` / `_s` file: a flat
/// normal with no occlusion and full height, and no specular.
const PBR_DEFAULTS: [[u8; 4]; 2] = [[128, 128, 255, 255], [0, 0, 0, 0]];

/// Eternal: whether the next atlas build draws its LabPBR atlases. Only a
/// shader pack reads them, and the two are as large as the colour atlas
/// (1.16 GB at 16384x8848), so they are made only while one is selected;
/// [`TextureAtlas::ensure_pbr`] makes them for an atlas built without.
static PBR_ATLASES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Eternal: sets whether the next atlas build draws the LabPBR atlases (a
/// shader pack is selected).
pub fn set_pbr_atlases(on: bool) {
    PBR_ATLASES.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Eternal: where each resource pack `_n` / `_s` image goes in the LabPBR
/// atlases. Cheap to keep (the images stay unopened), so an atlas built
/// while no shader pack wanted them can still draw them later.
struct PbrPlan {
    sprites: Vec<PbrSprite>,
}

struct PbrSprite {
    /// 0 for the normal atlas, 1 for specular.
    map: usize,
    content: ResourceContent,
    origin: (u32, u32),
    w: u32,
    h: u32,
    padding: u32,
}

/// Eternal: the `_n` and `_s` images' places in the colour atlas, `None`
/// when no sprite has either (the usual case, and no memory spent).
fn pbr_plan(
    inputs: &AtlasInputs,
    sources: &[Source],
    placements: &HashMap<String, Option<(u32, u32)>>,
    mip_level: u32,
) -> Option<PbrPlan> {
    let mut sprites = Vec::new();
    for src in sources {
        let Some(Some(origin)) = placements.get(src.name.as_str()) else {
            continue;
        };
        for (map, suffix) in ["_n", "_s"].into_iter().enumerate() {
            let Some(resource) = atlas_resource_id(&format!("{}{suffix}", src.name))
                .and_then(|id| inputs.sprites.get(&id))
            else {
                continue;
            };
            sprites.push(PbrSprite {
                map,
                content: resource.content.clone(),
                origin: *origin,
                w: src.w,
                h: src.h,
                padding: src.padding(mip_level),
            });
        }
    }
    (!sprites.is_empty()).then_some(PbrPlan { sprites })
}

impl PbrPlan {
    /// The `_n` and `_s` images laid out as the colour atlas, `None` when
    /// none of them decodes.
    fn draw(&self, (atlas_size, atlas_height): (u32, u32)) -> Option<Box<[Vec<u8>; 2]>> {
        let mut images: Option<Box<[Vec<u8>; 2]>> = None;
        for sprite in &self.sprites {
            let Some((data, width, height)) = util::load_resource_png(&sprite.content) else {
                continue;
            };
            let images = images.get_or_insert_with(|| {
                Box::new(
                    PBR_DEFAULTS.map(|texel| texel.repeat((atlas_size * atlas_height) as usize)),
                )
            });
            let (w, h) = (sprite.w, sprite.h);
            // The first frame, scaled to the sprite's size (packs often ship
            // these at a higher resolution).
            let frame_height = (width * h / w.max(1)).clamp(1, height);
            let mut scaled = vec![0u8; util::rgba_len(w, h)];
            for y in 0..h {
                for x in 0..w {
                    let sx = (x * width / w).min(width - 1);
                    let sy = (y * frame_height / h).min(frame_height - 1);
                    let from = ((sy * width + sx) * 4) as usize;
                    let to = ((y * w + x) * 4) as usize;
                    scaled[to..to + 4].copy_from_slice(&data[from..from + 4]);
                }
            }
            copy_rect_rgba(
                &scaled,
                w,
                h,
                &mut images[sprite.map],
                atlas_size,
                sprite.origin,
                sprite.padding,
            );
        }
        images
    }
}

/// Eternal: the LabPBR atlases on the GPU, one level each (a pack's sampler
/// clamps to it).
fn upload_pbr(
    device: &rhi::backend::Device,
    images: Box<[Vec<u8>; 2]>,
    (atlas_size, atlas_height): (u32, u32),
) -> Result<[rhi::backend::Texture; 2], String> {
    let [normal, specular] = *images;
    let mut textures = Vec::new();
    for (label, pixels) in [("atlas_normals", normal), ("atlas_specular", specular)] {
        let texture = rhi::backend::Texture::try_new(
            device,
            &util::sampled_texture_desc(label, atlas_size, atlas_height),
        )?;
        util::try_upload_image_level(
            device,
            texture.handle(),
            0,
            &pixels,
            atlas_size,
            atlas_height,
            "atlas_pbr_staging",
        )?;
        textures.push(texture);
    }
    tracing::info!("Atlas: LabPBR normal and specular atlases from the resource packs");
    Ok(textures.try_into().ok().expect("two textures"))
}

/// Maximum block-atlas mip level. Vanilla requests four levels and then lowers
/// this globally when any stitched block-atlas sprite cannot support them.
const MAX_MIP_LEVEL: u32 = 4;

/// The Mipmap Levels option (vanilla `Options.mipmapLevels`): the most mip
/// levels the next block atlas build makes, 0 for none.
static MIPMAP_LEVELS: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(MAX_MIP_LEVEL);

/// Eternal: the Anisotropic Filtering option's samples (1 is off).
static ANISOTROPY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// Eternal: sets Anisotropic Filtering; it takes effect on the next atlas
/// build. True when it changed.
pub fn set_anisotropy(samples: u32) -> bool {
    ANISOTROPY.swap(samples.clamp(1, 16), std::sync::atomic::Ordering::Relaxed)
        != samples.clamp(1, 16)
}

/// Sets the Mipmap Levels option; it takes effect on the next atlas build.
pub fn set_mipmap_levels(levels: u32) {
    MIPMAP_LEVELS.store(
        levels.min(MAX_MIP_LEVEL),
        std::sync::atomic::Ordering::Relaxed,
    );
}

struct Source {
    name: String,
    data: Vec<u8>,
    w: u32,
    h: u32,
    /// Over every frame, as vanilla's `SpriteContents.transparency` is.
    opaque: bool,
    translucent: bool,
    alpha_mask: Option<SpriteAlphaMask>,
    mip_source: Option<MipSource>,
    animation: Option<SpriteAnimation>,
}

impl Source {
    /// A texture that failed to load; packs as the missing tile.
    fn empty(name: &str) -> Self {
        Self {
            name: name.to_string(),
            data: Vec::new(),
            w: 0,
            h: 0,
            opaque: false,
            translucent: false,
            alpha_mask: None,
            mip_source: None,
            animation: None,
        }
    }

    fn padding(&self, mip_level: u32) -> u32 {
        sprite_padding(mip_level, self.mip_source.is_some())
    }

    /// Eternal: the image its mips are made from: its own pixels when it's
    /// a still sprite, which keeps no second copy.
    fn full_data(&self) -> &[u8] {
        match &self.mip_source {
            Some(mip) if !mip.full_data.is_empty() => &mip.full_data,
            _ => &self.data,
        }
    }
}

/// Vanilla `SpriteContents.AnimatedTexture`: the frames a sprite plays and
/// each unique frame's pixels.
struct SpriteAnimation {
    /// `(slot in pixels, ticks shown)` in play order.
    frames: Vec<(usize, u32)>,
    interpolate: bool,
    /// Each unique frame's levels, level 0 first. Level 0 only until
    /// `draw_levels_in_bands` cuts a mipped sprite's levels from its strip
    /// mips.
    pixels: Vec<Vec<Vec<u8>>>,
}

impl SpriteAnimation {
    /// `None` unless `layout` plays more than one frame.
    fn new(strip: &[u8], strip_width: u32, layout: &AnimationLayout) -> Option<Self> {
        if layout.frames.len() <= 1 {
            return None;
        }
        // Each frame's place among the unique ones, found once rather than
        // searched for every played frame.
        let slots: std::collections::HashMap<u32, usize> = layout
            .unique_frames
            .iter()
            .enumerate()
            .map(|(slot, &frame)| (frame, slot))
            .collect();
        let slot = |index| slots[&index];
        Some(Self {
            frames: layout
                .frames
                .iter()
                .map(|frame| (slot(frame.index), frame.time))
                .collect(),
            interpolate: layout.interpolate,
            pixels: layout
                .unique_frames
                .iter()
                .map(|&frame| vec![extract_frame_rgba(strip, strip_width, layout, frame)])
                .collect(),
        })
    }
}

/// Vanilla `SpriteContents.AnimationState`: a placed animated sprite and where
/// it is in its frames.
struct AnimatedSprite {
    /// The level-0 cell, padding included.
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    /// Eternal: the level-0 padding around the sprite. Its frames are kept
    /// without it and padded as they are uploaded: a mipped sprite's 16
    /// texel border made each 16x16 frame 9 times its size (41 MB of a
    /// server pack's animations).
    pad: u32,
    animation: SpriteAnimation,
    frame: usize,
    sub_frame: u32,
    /// The shown frame changed since the last upload. Vanilla's flag only
    /// covers the last tick; several ticks can pass between two frames here.
    dirty: bool,
    /// Eternal: an interpolated sprite's levels mixed ahead for the state
    /// `premix_for` names, filled a level at a time between ticks; the
    /// first `premix_done` are mixed. The buffers are reused tick to tick.
    premix: Vec<Vec<u8>>,
    premix_for: Option<(usize, u32)>,
    premix_done: usize,
    /// Eternal: waiting in the atlas's upload queue.
    queued: bool,
    /// Eternal: where its frames are in the atlas's [`FrameBank`]; its
    /// `animation.pixels` are empty then.
    bank: Option<BankSlot>,
}

/// Eternal: a sprite's frames in the [`FrameBank`]: every unique frame in
/// `animation.pixels` order from `offset`, each frame's levels one after
/// another, padded as they are uploaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BankSlot {
    offset: u64,
    levels: u32,
}

/// Eternal: the most a frame's padding may grow it, as a fraction, for the
/// sprite to go in the [`FrameBank`]. A mipped 16x16 sprite's 16 texel
/// border makes it 9 times its size and a 32x32 one's 4: those keep their
/// frames in RAM and are padded as they're uploaded. Unmipped sprites (a
/// one texel border) and mipped ones of 64x64 and up fit.
const BANK_MAX_PADDED: (u64, u64) = (9, 4);

/// Eternal: the frames of the non-interpolated animated sprites, padded, in
/// one device-local buffer that a frame change copies from into the atlas.
/// They were kept in RAM for the whole session (34 MB of a server pack's)
/// and padded and staged on the CPU at each change. Vanilla keeps animated
/// sprites' frames on the GPU too and draws them into the atlas
/// (`animate_sprite.vsh`).
struct FrameBank {
    buffer: rhi::backend::Buffer,
    bytes: u64,
    /// The frames, until a frame that copied them into `buffer` has gone to
    /// the GPU and every frame in flight with it has finished.
    staging: Option<rhi::backend::Buffer>,
    /// The copy into `buffer` went out with a submitted frame.
    filled: bool,
    /// The frame being recorded copies `staging` into `buffer`.
    fill_recorded: bool,
    /// Submitted frames left before `staging` is freed.
    staging_frames_left: u32,
}

impl FrameBank {
    /// Moves the frames of every sprite of `animated` that
    /// [`AnimatedSprite::bankable`] into a bank. `None`, leaving every sprite
    /// on the CPU path, when none qualifies or the memory can't be had.
    fn new(device: &rhi::backend::Device, animated: &mut [AnimatedSprite]) -> Option<Self> {
        let mut bytes = 0u64;
        let mut slots = Vec::new();
        for (i, sprite) in animated.iter().enumerate() {
            if sprite.bankable() {
                slots.push((i, bytes));
                bytes += sprite.frame_bytes() * sprite.animation.pixels.len() as u64;
            }
        }
        if bytes == 0 {
            return None;
        }
        // Their own memory, which goes back to the driver when freed.
        let buffer = match rhi::backend::Buffer::try_dedicated(
            device,
            "atlas_frame_bank",
            bytes,
            rhi::BufferUsages::COPY_SRC | rhi::BufferUsages::COPY_DST,
            rhi::MemoryLocation::Device,
        ) {
            Ok(buffer) => buffer,
            Err(error) => {
                tracing::warn!("Atlas: animation frames stay in RAM: {error}");
                return None;
            }
        };
        let mut staging = match rhi::backend::Buffer::try_dedicated(
            device,
            "atlas_frame_bank_staging",
            bytes,
            rhi::BufferUsages::COPY_SRC,
            rhi::MemoryLocation::staging(),
        ) {
            Ok(staging) => staging,
            Err(error) => {
                buffer.destroy(device);
                tracing::warn!("Atlas: animation frames stay in RAM: {error}");
                return None;
            }
        };
        for (i, offset) in slots {
            let sprite = &mut animated[i];
            let mut at = offset as usize;
            sprite.write_frames(|pixels| {
                staging.write_at(at, pixels);
                at += pixels.len();
            });
            let levels = sprite.levels();
            sprite.bank = Some(BankSlot { offset, levels });
            sprite.animation.pixels = Vec::new();
        }
        Some(Self {
            buffer,
            bytes,
            staging: Some(staging),
            filled: false,
            fill_recorded: false,
            staging_frames_left: 0,
        })
    }

    /// Copies the frames into the bank, before any copy reads them, until a
    /// frame that did so has been submitted: a frame given up after
    /// recording leaves the bank unfilled.
    fn record_fill(&mut self, encoder: &rhi::backend::CommandEncoder) {
        if self.filled {
            return;
        }
        let Some(staging) = &self.staging else {
            return;
        };
        encoder.copy_buffer(
            staging.handle(),
            self.buffer.handle(),
            &[rhi::BufferCopy::from_start(self.bytes)],
        );
        encoder.transition_buffers(rhi::BufferUse::CopyDst, rhi::BufferUse::CopySrc);
        self.fill_recorded = true;
    }

    /// A frame went to the GPU: the fill it held is done once
    /// `MAX_FRAMES_IN_FLIGHT` more have (one to spare), as
    /// [`util::Retired`] waits.
    fn submitted(&mut self, device: &rhi::backend::Device) {
        if std::mem::take(&mut self.fill_recorded) {
            self.filled = true;
            self.staging_frames_left = crate::MAX_FRAMES_IN_FLIGHT as u32 + 1;
            return;
        }
        if !self.filled || self.staging.is_none() {
            return;
        }
        self.staging_frames_left = self.staging_frames_left.saturating_sub(1);
        if self.staging_frames_left == 0
            && let Some(staging) = self.staging.take()
        {
            staging.destroy(device);
        }
    }

    /// Frees the bank, once the GPU is idle.
    fn destroy(self, device: &rhi::backend::Device) {
        if let Some(staging) = self.staging {
            staging.destroy(device);
        }
        self.buffer.destroy(device);
    }
}

impl AnimatedSprite {
    /// Vanilla `AnimationState.tick`.
    fn tick(&mut self) {
        self.sub_frame += 1;
        let (slot, time) = self.animation.frames[self.frame];
        if self.sub_frame >= time {
            self.frame = (self.frame + 1) % self.animation.frames.len();
            self.sub_frame = 0;
            self.dirty |= self.animation.frames[self.frame].0 != slot;
        }
    }

    /// Vanilla `AnimationState.needsToDraw`.
    fn needs_upload(&self) -> bool {
        self.animation.interpolate || self.dirty
    }

    fn levels(&self) -> u32 {
        match self.bank {
            Some(bank) => bank.levels,
            None => self.animation.pixels[0].len() as u32,
        }
    }

    /// Level `level` as vanilla's `drawToAtlas` writes it: the shown frame, or
    /// mixed toward the next one by the frame's progress. Not for a sprite in
    /// the [`FrameBank`], whose frames left RAM.
    fn level_pixels<'a>(&'a self, level: usize, scratch: &'a mut Vec<u8>) -> &'a [u8] {
        let frames = &self.animation.frames;
        let current = &self.animation.pixels[frames[self.frame].0][level];
        if !self.animation.interpolate {
            return self.padded_level(current, level, scratch);
        }
        if self.premix_for == Some((self.frame, self.sub_frame)) && level < self.premix_done {
            return &self.premix[level];
        }
        self.mix_level(self.frame, self.sub_frame, level, scratch);
        scratch
    }

    /// Eternal: `pixels`, level `level` of a frame, as it is uploaded.
    fn padded_level<'a>(
        &self,
        pixels: &'a [u8],
        level: usize,
        scratch: &'a mut Vec<u8>,
    ) -> &'a [u8] {
        if self.pad == 0 {
            return pixels;
        }
        self.pad_level(pixels, level, scratch);
        scratch
    }

    /// Eternal: whether its frames go in the [`FrameBank`]: shown as they
    /// are rather than mixed on the CPU, and grown by their padding no more
    /// than [`BANK_MAX_PADDED`].
    fn bankable(&self) -> bool {
        let unpadded = u64::from(self.width - 2 * self.pad) * u64::from(self.height - 2 * self.pad);
        let padded = u64::from(self.width) * u64::from(self.height);
        let (most, per) = BANK_MAX_PADDED;
        !self.animation.interpolate && padded * per <= unpadded * most
    }

    /// Eternal: the bytes of one frame's levels, padded.
    fn frame_bytes(&self) -> u64 {
        self.level_offset(self.levels())
    }

    /// Eternal: where level `level` starts in a padded frame's levels.
    fn level_offset(&self, level: u32) -> u64 {
        (0..level)
            .map(|level| util::rgba_len(self.width >> level, self.height >> level) as u64)
            .sum()
    }

    /// Eternal: where level `level` of the shown frame is in the bank.
    fn bank_offset(&self, bank: BankSlot, level: u32) -> u64 {
        let slot = self.animation.frames[self.frame].0 as u64;
        bank.offset + slot * self.frame_bytes() + self.level_offset(level)
    }

    /// Eternal: every unique frame's levels in [`BankSlot`] order, padded as
    /// [`Self::level_pixels`] uploads them.
    fn write_frames(&self, mut write: impl FnMut(&[u8])) {
        let mut scratch = Vec::new();
        for frame in &self.animation.pixels {
            for (level, pixels) in frame.iter().enumerate() {
                let padded = self.padded_level(pixels, level, &mut scratch);
                debug_assert_eq!(
                    padded.len(),
                    util::rgba_len(self.width >> level, self.height >> level)
                );
                write(padded);
            }
        }
    }

    /// Eternal: `pixels`, level `level` of a frame, with its padding.
    fn pad_level(&self, pixels: &[u8], level: usize, out: &mut Vec<u8>) {
        let pad = self.pad >> level;
        let (w, h) = (
            (self.width - 2 * self.pad) >> level,
            (self.height - 2 * self.pad) >> level,
        );
        let padded_width = w + 2 * pad;
        out.clear();
        out.resize(util::rgba_len(padded_width, h + 2 * pad), 0);
        copy_rect_rgba(pixels, w, h, out, padded_width, (pad, pad), pad);
    }

    /// `level` of frame `frame` mixed toward the next by `sub_frame`, padded.
    fn mix_level(&self, frame: usize, sub_frame: u32, level: usize, out: &mut Vec<u8>) {
        let frames = &self.animation.frames;
        let (slot, time) = frames[frame];
        let current = &self.animation.pixels[slot][level];
        let next = &self.animation.pixels[frames[(frame + 1) % frames.len()].0][level];
        // Vanilla packs the progress into the vertex index as an int of
        // thousandths.
        let thousandths = ((sub_frame as f32 / time as f32) * 1000.0) as i32;
        let thousandths = thousandths.clamp(0, 1000) as u32;
        if self.pad == 0 {
            mix_rgba8(current, next, thousandths, out);
            return;
        }
        // Mixed unpadded, a ninth of the texels, then padded.
        thread_local! {
            static MIXED: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        MIXED.with_borrow_mut(|mixed| {
            mix_rgba8(current, next, thousandths, mixed);
            self.pad_level(mixed, level, out);
        });
    }

    /// Eternal: the frame and sub-frame [`Self::tick`] moves on to.
    fn next_state(&self) -> (usize, u32) {
        let sub_frame = self.sub_frame + 1;
        if sub_frame >= self.animation.frames[self.frame].1 {
            ((self.frame + 1) % self.animation.frames.len(), 0)
        } else {
            (self.frame, sub_frame)
        }
    }

    /// Eternal: mixes the next level the coming tick will show, unless all
    /// are mixed; returns the bytes written.
    fn premix_step(&mut self) -> usize {
        let next = self.next_state();
        if self.premix_for != Some(next) {
            self.premix_for = Some(next);
            self.premix_done = 0;
        }
        let level = self.premix_done;
        let levels = self.animation.pixels[0].len();
        if level >= levels {
            return 0;
        }
        self.premix.resize_with(levels, Vec::new);
        let mut out = std::mem::take(&mut self.premix[level]);
        self.mix_level(next.0, next.1, level, &mut out);
        let bytes = out.len();
        self.premix[level] = out;
        self.premix_done += 1;
        bytes
    }
}

/// `animate_sprite_interpolate.fsh`: `mix` on the atlas's RGBA8 values, by
/// `thousandths` of the way to `next`.
///
/// Eternal: in integers, which the compiler vectorises; the float form with
/// `round` per byte was 2% of a busy hub's frame, as interpolated sprites
/// are written every frame. Equal to it but for exact halves, which round
/// up here.
fn mix_rgba8(current: &[u8], next: &[u8], thousandths: u32, out: &mut Vec<u8>) {
    let keep = 1000 - thousandths;
    out.clear();
    out.extend(
        current.iter().zip(next).map(|(&a, &b)| {
            ((u32::from(a) * keep + u32::from(b) * thousandths + 500) / 1000) as u8
        }),
    );
}

#[cfg(test)]
mod mix_tests {
    use super::mix_rgba8;

    #[test]
    fn integer_mix_matches_the_float_mix() {
        let mut out = Vec::new();
        for k in (0..=1000).step_by(7) {
            let progress = k as f32 / 1000.0;
            for a in (0..=255u8).step_by(3) {
                for b in (0..=255u8).step_by(5) {
                    mix_rgba8(&[a], &[b], k, &mut out);
                    let float = (f32::from(a) / 255.0 * (1.0 - progress)
                        + f32::from(b) / 255.0 * progress)
                        * 255.0;
                    assert!(
                        (f32::from(out[0]) - float).abs() <= 0.5 + 1e-3,
                        "{a} {b} {k}: {} vs {float}",
                        out[0]
                    );
                }
            }
        }
    }
}

/// Eternal: the fewest sprite levels uploaded in a frame while some wait.
const MIN_SPRITE_UPLOADS_PER_FRAME: usize = 8;

/// Eternal: the name suffix of a leaves sprite's opaque copy.
const SOLID_SUFFIX: &str = "#solid";

/// Eternal: `source`'s opaque copy if it is a still sprite mipped as
/// `dark_cutout` (leaves): its see-through texels take the dark colour
/// vanilla's Fast leaves show, at full alpha, so the solid pass draws it
/// the same with or without a shader pack.
fn solid_copy(source: &Source) -> Option<Source> {
    let mip = source.mip_source.as_ref()?;
    if mip.strategy != MipmapStrategy::DarkCutout
        || source.animation.is_some()
        || source.data.is_empty()
    {
        return None;
    }
    let mut data = source.data.clone();
    fill_transparent_rgb_with_dark_color(&mut data, source.w, source.h);
    for texel in data.chunks_exact_mut(4) {
        texel[3] = 255;
    }
    Some(Source {
        name: format!("{}{SOLID_SUFFIX}", source.name),
        w: source.w,
        h: source.h,
        opaque: true,
        translucent: false,
        alpha_mask: None,
        mip_source: Some(MipSource {
            full_data: Vec::new(),
            full_width: source.w,
            full_height: source.h,
            animation: mip.animation.clone(),
            strategy: MipmapStrategy::Mean,
            alpha_cutoff_bias: mip.alpha_cutoff_bias,
        }),
        animation: None,
        data,
    })
}

struct MipSource {
    /// The whole image, every frame; empty for a still sprite, whose
    /// [`Source::data`] is the same (see [`Source::full_data`]).
    full_data: Vec<u8>,
    full_width: u32,
    full_height: u32,
    animation: AnimationLayout,
    strategy: MipmapStrategy,
    alpha_cutoff_bias: f32,
}

#[derive(serde::Deserialize, Default)]
struct TextureMetadataFile {
    animation: Option<AnimationMetadata>,
    texture: Option<TextureMetadata>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum MipmapStrategy {
    #[default]
    Auto,
    Mean,
    Cutout,
    StrictCutout,
    DarkCutout,
}

#[derive(serde::Deserialize)]
struct TextureMetadata {
    #[serde(default)]
    mipmap_strategy: MipmapStrategy,
    #[serde(default)]
    alpha_cutoff_bias: f32,
}

#[derive(serde::Deserialize)]
struct AnimationMetadata {
    width: Option<u32>,
    height: Option<u32>,
    frames: Option<Vec<AnimationFrameSpec>>,
    frametime: Option<u32>,
    interpolate: Option<bool>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum AnimationFrameSpec {
    Index(u32),
    Timed { index: u32, time: Option<u32> },
}

impl AnimationFrameSpec {
    fn index(&self) -> u32 {
        match self {
            Self::Index(index) | Self::Timed { index, .. } => *index,
        }
    }

    fn has_valid_time(&self) -> bool {
        !matches!(self, Self::Timed { time: Some(0), .. })
    }

    fn time(&self) -> Option<u32> {
        match self {
            Self::Index(_) => None,
            Self::Timed { time, .. } => *time,
        }
    }
}

/// Vanilla `SpriteContents.FrameInfo`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AnimationFrame {
    index: u32,
    time: u32,
}

#[derive(Clone)]
struct AnimationLayout {
    frame_width: u32,
    frame_height: u32,
    frames_per_row: u32,
    unique_frames: Vec<u32>,
    initial_display_frame: u32,
    /// The frames played, empty for a still sprite.
    frames: Vec<AnimationFrame>,
    interpolate: bool,
}

fn static_animation_layout(width: u32, height: u32) -> AnimationLayout {
    AnimationLayout {
        frame_width: width,
        frame_height: height,
        frames_per_row: 1,
        unique_frames: vec![0],
        initial_display_frame: 0,
        frames: Vec::new(),
        interpolate: false,
    }
}

fn read_texture_metadata(resource: &SpriteInput) -> Option<TextureMetadataFile> {
    let Some(metadata) = resource.metadata.as_ref() else {
        return Some(TextureMetadataFile::default());
    };
    // Eternal: as Gson reads it: a byte-order mark skipped, and anything after
    // the first value ignored. Either failed the whole texture to missing,
    // not just its animation.
    let mut text = String::new();
    std::io::Read::read_to_string(&mut metadata.open().ok()?, &mut text).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::Deserializer::from_str(text)
        .into_iter()
        .next()?
        .ok()
}

/// Eternal: the most frames one animated texture may have.
const MAX_ANIMATION_FRAMES: u32 = 4096;

fn animation_layout_from_metadata(
    metadata: Option<&AnimationMetadata>,
    width: u32,
    height: u32,
) -> Option<AnimationLayout> {
    let Some(metadata) = metadata else {
        return Some(static_animation_layout(width, height));
    };
    if metadata.width == Some(0)
        || metadata.height == Some(0)
        || metadata.frametime == Some(0)
        || metadata
            .frames
            .as_ref()
            .is_some_and(|frames| frames.iter().any(|frame| !frame.has_valid_time()))
    {
        return None;
    }

    let min_dimension = width.min(height);
    let frame_width = metadata.width.unwrap_or_else(|| {
        if metadata.height.is_some() {
            width
        } else {
            min_dimension
        }
    });
    let frame_height = metadata.height.unwrap_or_else(|| {
        if metadata.width.is_some() {
            height
        } else {
            min_dimension
        }
    });
    if !width.is_multiple_of(frame_width) || !height.is_multiple_of(frame_height) {
        return None;
    }

    let frames_per_row = width / frame_width;
    let total_frames = frames_per_row * (height / frame_height);
    // Eternal: a server pack's 1x1 frames on a 4096-pixel image made
    // sixteen million frames, each its own allocation. Long real
    // animations run to a few hundred.
    if total_frames > MAX_ANIMATION_FRAMES {
        return None;
    }
    let frame_time = metadata.frametime.unwrap_or(1);
    let frames: Vec<AnimationFrame> = match &metadata.frames {
        Some(frames) => frames
            .iter()
            .map(|frame| AnimationFrame {
                index: frame.index(),
                time: frame.time().unwrap_or(frame_time),
            })
            .filter(|frame| frame.index < total_frames)
            .collect(),
        None => (0..total_frames)
            .map(|index| AnimationFrame {
                index,
                time: frame_time,
            })
            .collect(),
    };

    // SpriteContents drops the AnimatedTexture wrapper when zero or one valid
    // frame remains. In that case frame lookups ignore the metadata index and
    // sample the top-left logical frame from the original image.
    if frames.len() <= 1 {
        return Some(AnimationLayout {
            frame_width,
            frame_height,
            frames_per_row,
            ..static_animation_layout(width, height)
        });
    }

    let initial_display_frame = frames[0].index;
    let mut seen = HashSet::new();
    let unique_frames: Vec<u32> = frames
        .iter()
        .map(|frame| frame.index)
        .filter(|&index| seen.insert(index))
        .collect();

    Some(AnimationLayout {
        frame_width,
        frame_height,
        frames_per_row,
        unique_frames,
        initial_display_frame,
        frames,
        interpolate: metadata.interpolate.unwrap_or(false),
    })
}

fn extract_frame_rgba(
    data: &[u8],
    full_width: u32,
    layout: &AnimationLayout,
    frame: u32,
) -> Vec<u8> {
    let frame_x = frame % layout.frames_per_row;
    let frame_y = frame / layout.frames_per_row;
    let row_bytes = full_width as usize * 4;
    let frame_row_bytes = layout.frame_width as usize * 4;
    let mut output = Vec::with_capacity(util::rgba_len(layout.frame_width, layout.frame_height));
    for y in 0..layout.frame_height {
        let source_y = frame_y * layout.frame_height + y;
        let start = source_y as usize * row_bytes + frame_x as usize * frame_row_bytes;
        output.extend_from_slice(&data[start..start + frame_row_bytes]);
    }
    output
}

#[derive(Clone)]
pub struct SpriteAlphaMask {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<Vec<bool>>,
}

impl SpriteAlphaMask {
    fn frame_is_opaque(&self, frame: &[bool], x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return false;
        }
        frame[y as usize * self.width as usize + x as usize]
    }

    pub fn has_exposed_edge(&self, x: i32, y: i32, neighbor_x: i32, neighbor_y: i32) -> bool {
        self.frames.iter().any(|frame| {
            self.frame_is_opaque(frame, x, y)
                && !self.frame_is_opaque(frame, neighbor_x, neighbor_y)
        })
    }

    #[cfg(test)]
    fn is_opaque_in_any_frame(&self, x: i32, y: i32) -> bool {
        self.frames
            .iter()
            .any(|frame| self.frame_is_opaque(frame, x, y))
    }
}

fn sprite_alpha_mask_from_rgba(
    data: &[u8],
    full_width: u32,
    layout: &AnimationLayout,
) -> SpriteAlphaMask {
    let frames = layout
        .unique_frames
        .iter()
        .map(|frame| {
            extract_frame_rgba(data, full_width, layout, *frame)
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[3] != 0)
                .collect()
        })
        .collect();
    SpriteAlphaMask {
        width: layout.frame_width,
        height: layout.frame_height,
        frames,
    }
}

/// Selected on the application thread; only source-pinned factories cross to
/// the atlas workers, including metadata from the same winning resource floor.
pub struct AtlasInputs {
    sprites: HashMap<ResourceId, SpriteInput>,
    /// Eternal: resource packs' connected-texture files.
    ctm: super::ctm::build::CtmInputs,
    /// Eternal: resource packs' custom animations.
    custom_anim: crate::custom_anim::Inputs,
    /// Eternal: a resource pack's `bettergrass.properties`.
    better_grass: super::better_grass::BetterGrassInputs,
}

struct SpriteInput {
    content: ResourceContent,
    metadata: Option<ResourceContent>,
}

impl AtlasInputs {
    pub fn prepare(resources: &dyn ResourceManager) -> std::io::Result<Self> {
        let mut sprites: HashMap<ResourceId, SpriteInput> = resources
            .list_resources("textures", &|id| id.path().ends_with(".png"))?
            .into_iter()
            .map(|(id, resource)| {
                let selected = SpriteInput {
                    content: resource.content().clone(),
                    metadata: resource.metadata(),
                };
                (id, selected)
            })
            .collect();
        // Eternal: custom item textures, under their atlas ids.
        for (id, content, metadata) in eternal_bake::cit::sprites(resources) {
            sprites.insert(id, SpriteInput { content, metadata });
        }
        // Eternal: the atlas definitions' paletted permutations.
        for (id, content) in super::paletted::sprites(resources) {
            sprites.insert(
                id,
                SpriteInput {
                    content,
                    metadata: None,
                },
            );
        }
        Ok(Self {
            sprites,
            ctm: super::ctm::build::CtmInputs::prepare(resources)?,
            custom_anim: crate::custom_anim::Inputs::prepare(resources),
            better_grass: super::better_grass::BetterGrassInputs::prepare(resources),
        })
    }
}

fn load_source(name: &str, inputs: &AtlasInputs, retain_alpha_mask: bool) -> Source {
    let resource = atlas_resource_id(name).and_then(|id| inputs.sprites.get(&id));
    let Some(resource) = resource else {
        tracing::warn!("Missing texture: {name}");
        return Source::empty(name);
    };
    match util::load_resource_png(&resource.content) {
        Some((data, width, height)) => {
            let Some(metadata) = read_texture_metadata(resource) else {
                tracing::warn!("Invalid texture metadata: {name}");
                return Source::empty(name);
            };
            let Some(animation) =
                animation_layout_from_metadata(metadata.animation.as_ref(), width, height)
            else {
                tracing::warn!("Invalid texture animation metadata: {name}");
                return Source::empty(name);
            };
            let alpha_mask =
                retain_alpha_mask.then(|| sprite_alpha_mask_from_rgba(&data, width, &animation));
            let (opaque, translucent) = sprite_transparency(&data);
            let sprite_animation = SpriteAnimation::new(&data, width, &animation);
            // Eternal: a still sprite's frame is its whole image, kept once.
            let still = animation.frame_width == width && animation.frame_height == height;
            let (display, data) = if still {
                (data, Vec::new())
            } else {
                let display =
                    extract_frame_rgba(&data, width, &animation, animation.initial_display_frame);
                (display, data)
            };
            let texture = metadata.texture.as_ref();
            let mip_source = uses_block_atlas_mip_chain(name).then(|| MipSource {
                full_data: data,
                full_width: width,
                full_height: height,
                animation: animation.clone(),
                strategy: texture.map(|t| t.mipmap_strategy).unwrap_or_default(),
                alpha_cutoff_bias: texture.map(|t| t.alpha_cutoff_bias).unwrap_or(0.0),
            });
            Source {
                name: name.to_string(),
                data: display,
                w: animation.frame_width,
                h: animation.frame_height,
                opaque,
                translucent,
                alpha_mask,
                mip_source,
                animation: sprite_animation,
            }
        }
        None => {
            tracing::warn!("Missing texture: {name}");
            Source::empty(name)
        }
    }
}

/// Eternal: sprites packed on top of the models' textures: the client's
/// particles, which it sets at start ([`set_extra_sprites`]).
static EXTRA_SPRITES: std::sync::OnceLock<fn() -> Vec<&'static str>> = std::sync::OnceLock::new();

/// Sets the sprites the atlas packs besides the models' textures.
pub fn set_extra_sprites(sprites: fn() -> Vec<&'static str>) {
    let _ = EXTRA_SPRITES.set(sprites);
}

/// Every texture the block atlas packs for `render_assets`, and the
/// flat-generated item textures among them.
pub fn atlas_texture_names(render_assets: &BlockRenderAssets) -> (HashSet<&str>, HashSet<&str>) {
    let generated_item_textures: HashSet<&str> = render_assets.flat_item_textures().collect();
    let texture_names = render_assets
        .texture_names()
        .chain(generated_item_textures.iter().copied())
        .chain(
            EXTRA_SPRITES
                .get()
                .map(|sprites| sprites())
                .unwrap_or_default(),
        )
        .chain(FluidModel::sprites())
        .collect();
    (texture_names, generated_item_textures)
}

/// [`TextureAtlas::build_cpu`]'s output: everything the GPU upload consumes.
pub struct AtlasCpu {
    pub uv_map: AtlasUVMap,
    atlas_size: u32,
    /// Eternal: see [`TextureAtlas::height`].
    atlas_height: u32,
    mip_level: u32,
    sources: Vec<Source>,
    placements: HashMap<String, Option<(u32, u32)>>,
    /// The missing tile's level-0 origin.
    missing: (u32, u32),
    /// Eternal: custom animations and what they were read from.
    custom_anim: (
        Arc<crate::custom_anim::Defs>,
        Vec<crate::custom_anim::Target>,
    ),
    /// Eternal: the LabPBR atlases' pixels, see [`TextureAtlas::pbr`]; drawn
    /// only while a shader pack is selected ([`set_pbr_atlases`]).
    pbr: Option<Box<[Vec<u8>; 2]>>,
    /// Eternal: what draws them, see [`TextureAtlas::pbr_plan`].
    pbr_plan: Option<PbrPlan>,
}

impl TextureAtlas {
    /// Uploads [`Self::build_cpu`]'s output.
    pub fn upload(device: &rhi::backend::Device, cpu: AtlasCpu) -> Result<Self, String> {
        let AtlasCpu {
            uv_map,
            atlas_size,
            atlas_height,
            mip_level,
            mut sources,
            placements,
            missing,
            custom_anim: (custom_anim_defs, mut custom_anim),
            pbr,
            pbr_plan,
        } = cpu;
        let pbr = pbr
            .map(|images| upload_pbr(device, images, (atlas_size, atlas_height)))
            .transpose()?;

        let sprite_rects = rhi::backend::Buffer::try_with_data(
            device,
            "atlas_sprite_rects",
            bytemuck::cast_slice(&uv_map.rects),
            rhi::BufferUsages::STORAGE,
        )?;

        let mip_levels = mip_level + 1;
        let texture = rhi::backend::Texture::try_new(
            device,
            &rhi::TextureDesc {
                mip_levels,
                ..util::sampled_texture_desc("atlas_image", atlas_size, atlas_height)
            },
        )?;
        // Eternal: every level is drawn and uploaded a band of rows at a
        // time, never whole: a server pack's 16384x16384 atlas held its 1 GB
        // level 0 from the build to the upload, then its smaller levels and
        // every sprite's mips at once (a 1.49 GB peak, 0.48 GB settled).
        let band_rows = util::level_band_rows(atlas_size, atlas_height, mip_levels);
        let mut bands = util::LevelBands::try_new(
            device,
            texture.handle(),
            mip_levels,
            atlas_size,
            band_rows,
            "atlas_staging",
        )?;
        let drawn = draw_levels_in_bands(
            (atlas_size, atlas_height),
            mip_level,
            &mut sources,
            &placements,
            missing,
            band_rows,
            |first_row, levels| bands.upload(device, first_row, levels),
        );
        bands.destroy(device);
        drawn?;

        // Eternal: with Video Settings' Anisotropic Filtering, which only
        // mipped sheets use.
        let anisotropy = if mip_levels > 1 {
            ANISOTROPY.load(std::sync::atomic::Ordering::Relaxed) as f32
        } else {
            1.0
        };
        let sampler = rhi::backend::try_create_sampler(
            device,
            &rhi::SamplerDesc {
                max_anisotropy: anisotropy.max(1.0),
                ..rhi::SamplerDesc::NEAREST.with_mips(mip_levels)
            },
        )?;

        let mut animated: Vec<AnimatedSprite> = sources
            .into_iter()
            .filter_map(|source| {
                let (x, y) = (*placements.get(source.name.as_str())?)?;
                let pad = source.padding(mip_level);
                // Vanilla redraws the padded cell (`animate_sprite.vsh`);
                // the padding is added at upload (`AnimatedSprite::pad`).
                let mut animation = source.animation?;
                for levels in &mut animation.pixels {
                    for pixels in levels.iter_mut() {
                        pixels.shrink_to_fit();
                    }
                }
                Some(AnimatedSprite {
                    x: x - pad,
                    y: y - pad,
                    width: source.w + 2 * pad,
                    height: source.h + 2 * pad,
                    pad,
                    animation,
                    frame: 0,
                    sub_frame: 0,
                    dirty: false,
                    premix: Vec::new(),
                    premix_for: None,
                    premix_done: 0,
                    queued: false,
                    bank: None,
                })
            })
            .collect();
        // Eternal: the frames shown unmixed go to video memory, filled by the
        // first frame recorded, as the other animations' uploads are.
        let frame_bank = FrameBank::new(device, &mut animated);
        // Every level of every sprite left on the CPU, padded as uploaded.
        let staging_bytes: usize = animated
            .iter()
            .filter(|sprite| sprite.bank.is_none())
            .flat_map(|sprite| {
                (0..sprite.levels())
                    .map(|level| util::rgba_len(sprite.width >> level, sprite.height >> level))
            })
            .sum();
        for target in &mut custom_anim {
            target.init_gpu(device);
        }
        crate::custom_anim::install(custom_anim_defs);
        let animation_staging = if staging_bytes == 0 {
            Vec::new()
        } else {
            util::create_per_frame_staging_buffers(device, staging_bytes as u64, "atlas_animation")
        };

        tracing::info!(
            "Atlas built: {atlas_size}x{atlas_height}, mip level {mip_level}, {} regions, {} animated ({} with frames in video memory, {:.1} MB)",
            uv_map.regions.len(),
            animated.len(),
            animated
                .iter()
                .filter(|sprite| sprite.bank.is_some())
                .count(),
            frame_bank.as_ref().map_or(0, |bank| bank.bytes) as f64 / (1 << 20) as f64,
        );

        Ok(Self {
            texture,
            sampler,
            sprite_rects,
            uv_map,
            size: atlas_size,
            height: atlas_height,
            mip_levels,
            animated,
            animation_ticked: false,
            frames_since_tick: 0,
            frames_per_tick: 1,
            premix_at: 0,
            upload_queue: std::collections::VecDeque::new(),
            uploads_per_frame: usize::MAX,
            animation_staging,
            frame_bank,
            custom_anim,
            pbr,
            pbr_plan,
        })
    }

    /// Vanilla `TextureAtlas.cycleAnimationFrames`' tick half; the upload
    /// waits for [`Self::record_animation_upload`].
    pub fn tick_animations(&mut self) {
        for sprite in &mut self.animated {
            sprite.tick();
        }
        self.animation_ticked = true;
    }

    /// Holds every animated sprite on its first frame.
    pub fn hold_animations(&mut self) {
        for sprite in &mut self.animated {
            sprite.dirty |= sprite.frame != 0;
            sprite.frame = 0;
            sprite.sub_frame = 0;
        }
        self.animation_ticked = true;
    }

    /// Eternal: the frames a tick's uploads are spread over: half of those a
    /// tick takes, so every sprite shows its new state well before the next
    /// tick; one (all at once, as vanilla) at a low frame rate.
    fn upload_frames(&self) -> u32 {
        (self.frames_per_tick / 2).max(1)
    }

    /// Eternal: mixes some of what the next tick's interpolated sprites show,
    /// so that tick's upload only copies it. Mixing every level at the tick
    /// was a third of a millisecond, much of the slowest 1% of frames; spread
    /// over the frames between ticks it is a few microseconds each. A share
    /// of the bytes per frame, so a tick at a low frame rate finds most of
    /// it done; what isn't is mixed then as before.
    fn premix_step(&mut self) {
        let total: usize = self
            .animated
            .iter()
            .filter(|s| s.animation.interpolate)
            .flat_map(|s| &s.animation.pixels[0])
            .map(Vec::len)
            .sum();
        if total == 0 {
            return;
        }
        let spread = self
            .frames_per_tick
            .saturating_sub(self.upload_frames())
            .max(1) as usize;
        let budget = total.div_ceil(spread);
        let mut done = 0;
        let mut idle = 0;
        while done < budget && idle < self.animated.len() {
            let at = self.premix_at % self.animated.len();
            let sprite = &mut self.animated[at];
            let wrote = if sprite.animation.interpolate {
                sprite.premix_step()
            } else {
                0
            };
            if wrote == 0 {
                self.premix_at = at + 1;
                idle += 1;
            } else {
                done += wrote;
                idle = 0;
            }
        }
    }

    /// Vanilla `uploadAnimationFrames`: writes every sprite that needs it
    /// into its rectangle at each of its levels.
    pub fn record_animation_upload(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
    ) {
        // Eternal: the frame bank filled before any copy below reads it.
        if let Some(bank) = &mut self.frame_bank {
            bank.record_fill(encoder);
        }
        // Eternal: custom animations.
        crate::custom_anim::record_atlas(
            &mut self.custom_anim,
            encoder,
            frame,
            self.texture.handle(),
            self.mip_levels,
        );
        if std::mem::take(&mut self.animation_ticked) {
            // Eternal: the frames the last tick took, which the next tick's
            // mixing and this one's uploads are spread over.
            self.frames_per_tick = std::mem::take(&mut self.frames_since_tick).max(1);
            for (i, sprite) in self.animated.iter_mut().enumerate() {
                if sprite.needs_upload() && !sprite.queued {
                    sprite.queued = true;
                    self.upload_queue.push_back(i);
                }
            }
            let regions: usize = self
                .upload_queue
                .iter()
                .map(|&i| self.animated[i].levels() as usize)
                .sum();
            self.uploads_per_frame = regions
                .div_ceil(self.upload_frames() as usize)
                .max(MIN_SPRITE_UPLOADS_PER_FRAME);
        } else {
            self.frames_since_tick += 1;
            if self.upload_queue.is_empty() {
                self.premix_step();
                return;
            }
        }
        // Eternal: a sprite in the frame bank copies from it; the others are
        // staged.
        let mut staging = self.animation_staging.get_mut(frame);
        let mut copies = Vec::new();
        let mut bank_copies = Vec::new();
        let mut offset = 0;
        let mut scratch = Vec::new();
        while copies.len() + bank_copies.len() < self.uploads_per_frame
            && let Some(i) = self.upload_queue.pop_front()
        {
            let sprite = &mut self.animated[i];
            sprite.queued = false;
            sprite.dirty = false;
            let sprite = &*sprite;
            for level in 0..sprite.levels() {
                let region = |buffer_offset| rhi::TexelCopy {
                    buffer_offset,
                    mip_level: level,
                    layer: 0,
                    origin: [sprite.x >> level, sprite.y >> level],
                    width: sprite.width >> level,
                    height: sprite.height >> level,
                };
                if let Some(bank) = sprite.bank {
                    bank_copies.push(region(sprite.bank_offset(bank, level)));
                } else if let Some(staging) = staging.as_deref_mut() {
                    let pixels = sprite.level_pixels(level as usize, &mut scratch);
                    staging.write_at(offset, pixels);
                    copies.push(region(offset as u64));
                    offset += pixels.len();
                }
            }
        }
        if copies.is_empty() && bank_copies.is_empty() {
            return;
        }
        let transition = |from, to| rhi::backend::TextureTransition {
            texture: self.texture.handle(),
            range: rhi::TextureRange {
                mips: self.mip_levels,
                ..rhi::TextureRange::BASE
            },
            from,
            to,
        };
        encoder.transition_textures(&[transition(
            rhi::TextureUse::ShaderRead,
            rhi::TextureUse::CopyDst,
        )]);
        if let Some(staging) = staging
            && !copies.is_empty()
        {
            encoder.copy_buffer_to_texture(staging.handle(), self.texture.handle(), &copies);
        }
        if let Some(bank) = &self.frame_bank
            && !bank_copies.is_empty()
        {
            encoder.copy_buffer_to_texture(
                bank.buffer.handle(),
                self.texture.handle(),
                &bank_copies,
            );
        }
        encoder.transition_textures(&[transition(
            rhi::TextureUse::CopyDst,
            rhi::TextureUse::ShaderRead,
        )]);
    }

    /// Eternal: the frame that ran the last [`Self::record_animation_upload`]
    /// went to the GPU. Frees the frame bank's staging once it is done with.
    pub fn submitted(&mut self, device: &rhi::backend::Device) {
        if let Some(bank) = &mut self.frame_bank {
            bank.submitted(device);
        }
    }

    /// The CPU half of [`Self::build`]: loads and packs every sprite and
    /// makes the UV map, with no GPU work. Eternal: the atlas's pixels are
    /// drawn by [`Self::upload`], a band at a time.
    pub fn build_cpu(
        inputs: &AtlasInputs,
        texture_names: &HashSet<&str>,
        generated_item_textures: &HashSet<&str>,
        progress: Option<&LoadProgress>,
    ) -> AtlasCpu {
        let names: Vec<&str> = texture_names.iter().copied().collect();
        LoadProgress::begin_stage(progress, LoadStage::Textures, names.len());
        let mut sources: Vec<Source> = eternal_core::util::parallel_map(&names, |&name| {
            let source = load_source(name, inputs, generated_item_textures.contains(name));
            LoadProgress::step(progress);
            source
        });

        // Eternal: an opaque copy of each still leaves sprite, for Fast
        // leaves.
        let solid: Vec<Source> = sources.iter().filter_map(solid_copy).collect();
        sources.extend(solid);
        let mip_level = effective_mip_level(&sources);
        let mip_align = 1 << mip_level;
        // Eternal: connected textures' tiles join the sheet.
        let ctm_plan = ctm_sources(inputs, &mut sources, mip_align);
        let block_pad = sprite_padding(mip_level, true);
        // Vanilla `Stitcher.HOLDER_COMPARATOR`'s last key; the packer sorts by
        // size stably.
        sources.sort_by(|a, b| a.name.cmp(&b.name));
        let packed_sources: Vec<(&Source, u32)> = sources
            .iter()
            .filter(|s| !s.data.is_empty())
            .map(|s| (s, s.padding(mip_level)))
            .collect();
        // Vanilla `Stitcher.smallestFittingMinTexel`. One atlas holds every
        // sheet here, so all cells keep the block sheet's mip alignment.
        let cell = |w: u32, h: u32, pad: u32| {
            (
                (w + 2 * pad).next_multiple_of(mip_align),
                (h + 2 * pad).next_multiple_of(mip_align),
            )
        };
        let sizes: Vec<(u32, u32)> = std::iter::once(cell(MISSING_TILE, MISSING_TILE, block_pad))
            .chain(packed_sources.iter().map(|&(s, pad)| cell(s.w, s.h, pad)))
            .collect();

        let max_size = util::max_texture_size();
        let (atlas_size, packed, all_fit) = packing::fit_atlas_size(&sizes, 0, max_size);
        if !all_fit {
            tracing::warn!("Atlas at {max_size} cap; oversize sources fall back to missing tile");
        }
        let inset = |cell: Option<(u32, u32)>, pad| cell.map(|(x, y)| (x + pad, y + pad));
        // Only an atlas already past its cap loses the missing tile; it then
        // overlaps whatever owns the first cell rather than vanishing.
        let missing = inset(packed[0], block_pad).unwrap_or((block_pad, block_pad));
        // Eternal: only the rows the shelves reached, where vanilla keeps the
        // atlas square: a 16384 atlas filled to 8848 rows is 1 GB smaller in
        // memory and video memory with its mips. A multiple of the mip
        // alignment, so every level halves evenly.
        let atlas_height = packed
            .iter()
            .zip(&sizes)
            .filter_map(|(placement, &(_, h))| placement.map(|(_, y)| y + h))
            .max()
            .unwrap_or(0)
            .next_multiple_of(mip_align)
            .clamp(mip_align, atlas_size);
        let size = (atlas_size, atlas_height);
        let missing_region = pixel_region(missing.0, missing.1, MISSING_TILE, MISSING_TILE, size);
        let placements: HashMap<String, Option<(u32, u32)>> = packed_sources
            .iter()
            .zip(&packed[1..])
            .map(|(&(s, pad), &placement)| (s.name.clone(), inset(placement, pad)))
            .collect();

        // Eternal: the pixels are drawn at upload, a band at a time
        // (`draw_levels_in_bands`), never as one whole level here.
        let mut regions = HashMap::new();
        let mut sprite_alpha_masks = HashMap::new();
        let mut sprite_pixels = HashMap::new();
        let mut rects = vec![missing_region.pixel_rect];
        // Eternal: terrain vertices name their sprite in `SPRITE_BITS` bits;
        // block textures are numbered first so terrain keeps its own when a
        // pack brings more (Hypixel SkyBlock item packs carry thousands of
        // CIT textures). Past the limit a sprite keeps its place for items
        // and everything drawn by coordinates, and only terrain shows it as
        // the missing texture. This panicked, and a saved pack selection
        // then crashed every launch.
        let mut ordered: Vec<&Source> = sources.iter().collect();
        ordered.sort_by_key(|src| !src.name.contains("block/"));
        let mut unnumbered = 0usize;
        for src in ordered {
            match placements.get(src.name.as_str()) {
                Some(Some((cx, cy))) => {
                    let mut region = pixel_region(*cx, *cy, src.w, src.h, size);
                    region.opaque = src.opaque;
                    region.translucent = src.translucent;
                    match u16::try_from(rects.len())
                        .ok()
                        .filter(|&id| id < 1 << crate::chunk::mesher::SPRITE_BITS)
                    {
                        Some(id) => {
                            region.sprite = id;
                            rects.push(region.pixel_rect);
                        }
                        None => {
                            region.sprite = missing_region.sprite;
                            unnumbered += 1;
                        }
                    }
                    if let Some(mask) = &src.alpha_mask {
                        sprite_alpha_masks.insert(src.name.clone(), mask.clone());
                    }
                    if let Some(mip) = &src.mip_source {
                        sprite_pixels.insert(
                            src.name.clone(),
                            SpritePixels::for_distant(
                                &src.data,
                                src.w,
                                src.h,
                                mip.strategy == MipmapStrategy::DarkCutout,
                            ),
                        );
                    }
                    regions.insert(src.name.clone(), region);
                }
                _ => {
                    regions.insert(src.name.clone(), missing_region);
                }
            }
        }

        if unnumbered > 0 {
            tracing::warn!(
                "{unnumbered} textures past the atlas's {} sprites: items show them, terrain shows them as missing",
                1u32 << crate::chunk::mesher::SPRITE_BITS
            );
        }
        let solid_variants: HashMap<u16, AtlasRegion> = regions
            .iter()
            .filter_map(|(name, solid)| {
                let base = regions.get(name.strip_suffix(SOLID_SUFFIX)?)?;
                (solid.sprite != missing_region.sprite).then_some((base.sprite, *solid))
            })
            .collect();
        let mut uv_map = AtlasUVMap::new(
            regions,
            sprite_alpha_masks,
            sprite_pixels,
            rects,
            missing_region,
        );
        uv_map.solid_variants = Arc::new(solid_variants);
        // Eternal: connected textures, now their tiles have a place.
        uv_map.ctm = Arc::new(ctm_plan.resolve(&|name| {
            uv_map
                .regions
                .get(name)
                .copied()
                .filter(|r| r.sprite != missing_region.sprite)
        }));

        // Eternal: Better Grass, now its textures have a place.
        uv_map.better_grass = Arc::new(super::better_grass::BetterGrassTable::resolve(
            &inputs.better_grass,
            &|name| {
                uv_map
                    .regions
                    .get(name)
                    .copied()
                    .filter(|r| r.sprite != missing_region.sprite)
            },
        ));

        // Eternal: custom animations of sprites, now they have a place.
        // Eternal: LabPBR atlases, before the colour pixels move on.
        let pbr_plan = pbr_plan(inputs, &sources, &placements, mip_level);
        let pbr = pbr_plan
            .as_ref()
            .filter(|_| PBR_ATLASES.load(std::sync::atomic::Ordering::Relaxed))
            .and_then(|plan| plan.draw(size));
        let custom_anim = crate::custom_anim::plan_atlas(
            &inputs.custom_anim,
            &|name| {
                let (cx, cy) = (*placements.get(name)?)?;
                let source = sources.iter().find(|s| s.name == name)?;
                Some(([cx, cy], [source.w, source.h]))
            },
            mip_level + 1,
        );
        AtlasCpu {
            uv_map,
            atlas_size,
            atlas_height,
            mip_level,
            sources,
            placements,
            missing,
            custom_anim,
            pbr,
            pbr_plan,
        }
    }

    /// Eternal: draws and uploads the LabPBR atlases if this atlas was built
    /// without them while a resource pack has `_n` / `_s` images: a shader
    /// pack was selected after the build. Runs on the caller's thread.
    pub fn ensure_pbr(&mut self, device: &rhi::backend::Device) -> Result<(), String> {
        if self.pbr.is_some() {
            return Ok(());
        }
        let size = (self.size, self.height);
        let Some(images) = self.pbr_plan.as_ref().and_then(|plan| plan.draw(size)) else {
            return Ok(());
        };
        self.pbr = Some(upload_pbr(device, images, size)?);
        Ok(())
    }

    /// Eternal: hands back the LabPBR atlases, for the caller to free once no
    /// frame in flight reads them (no shader pack is selected any more).
    /// [`Self::ensure_pbr`] makes them again.
    pub fn take_pbr(&mut self) -> Option<[rhi::backend::Texture; 2]> {
        self.pbr.take()
    }

    /// Byte size of `sprite_rects`, for its descriptor range.
    pub fn sprite_rects_bytes(&self) -> u64 {
        (self.uv_map.rects.len() * size_of::<[u32; 4]>()) as u64
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.animation_staging);
        if let Some(bank) = self.frame_bank.take() {
            bank.destroy(device);
        }
        for target in &mut self.custom_anim {
            target.destroy(device);
        }
        self.sampler.destroy(device);
        std::mem::take(&mut self.texture).destroy(device);
        std::mem::take(&mut self.sprite_rects).destroy(device);
        if let Some(pbr) = self.pbr.take() {
            for texture in pbr {
                texture.destroy(device);
            }
        }
    }
}

/// Eternal: plans connected textures from the packs' files and the loaded
/// glass textures, and adds their tiles to `sources`; the plan is resolved
/// once the atlas is packed.
fn ctm_sources(
    inputs: &AtlasInputs,
    sources: &mut Vec<Source>,
    mip_align: u32,
) -> super::ctm::build::CtmPlan {
    let packed = sources.iter().filter(|s| !s.data.is_empty()).count();
    // Room under the vertex's sprite field, the missing tile and a margin.
    let budget = (1usize << crate::chunk::mesher::SPRITE_BITS).saturating_sub(packed + 64);
    let base = |name: &str| {
        let source = sources
            .iter()
            .find(|s| s.name == name && !s.data.is_empty())?;
        let texels = util::rgba_len(source.w, source.h);
        Some((source.data[..texels].to_vec(), source.w, source.h))
    };
    let read_texture = |id: &ResourceId| inputs.sprites.get(id).map(|s| s.content.clone());
    let mut plan =
        super::ctm::build::CtmPlan::build(&inputs.ctm, &read_texture, &base, budget, mip_align);
    let likes: HashSet<&str> = plan
        .images
        .iter()
        .filter_map(|i| i.like.as_deref())
        .collect();
    let mips: HashMap<String, (MipmapStrategy, f32)> = sources
        .iter()
        .filter(|s| likes.contains(s.name.as_str()))
        .filter_map(|s| {
            let mip = s.mip_source.as_ref()?;
            Some((s.name.clone(), (mip.strategy, mip.alpha_cutoff_bias)))
        })
        .collect();
    for image in std::mem::take(&mut plan.images) {
        let (strategy, alpha_cutoff_bias) = image
            .like
            .as_deref()
            .and_then(|name| mips.get(name).copied())
            .unwrap_or_default();
        let (opaque, translucent) = sprite_transparency(&image.rgba);
        let (w, h) = (image.width, image.height);
        sources.push(Source {
            name: image.name,
            data: image.rgba,
            w,
            h,
            opaque,
            translucent,
            alpha_mask: None,
            mip_source: Some(MipSource {
                full_data: Vec::new(),
                full_width: w,
                full_height: h,
                animation: static_animation_layout(w, h),
                strategy,
                alpha_cutoff_bias,
            }),
            animation: None,
        });
    }
    plan
}

fn effective_mip_level(sources: &[Source]) -> u32 {
    sources
        .iter()
        .filter(|source| !source.data.is_empty() && source.mip_source.is_some())
        .fold(
            MIPMAP_LEVELS.load(std::sync::atomic::Ordering::Relaxed),
            |level, source| level.min(source.w.trailing_zeros().min(source.h.trailing_zeros())),
        )
}

/// Eternal: each mipped sprite's level 0 as [`build_mip_chain`] would draw
/// it, from its own image (whose fully transparent texels keep their
/// colours). With [`build_mip_chain`], the whole-level drawing that
/// [`draw_levels_in_bands`] must match byte for byte.
#[cfg(test)]
fn redraw_level_zero(
    atlas_pixels: &mut [u8],
    atlas_size: u32,
    mip_level: u32,
    sources: &[Source],
    placements: &HashMap<String, Option<(u32, u32)>>,
) {
    let pad = sprite_padding(mip_level, true);
    for source in sources {
        let (Some(mip_source), Some(Some(origin))) =
            (&source.mip_source, placements.get(source.name.as_str()))
        else {
            continue;
        };
        let layout = &mip_source.animation;
        let mut full = source.full_data().to_vec();
        prepare_level_zero(
            &mut full,
            mip_source.full_width,
            mip_source.full_height,
            mip_source.strategy,
        );
        let frame = extract_frame_rgba_at_mip(
            &full,
            mip_source.full_width,
            layout,
            layout.initial_display_frame,
            0,
        );
        copy_rect_rgba(
            &frame,
            source.w,
            source.h,
            atlas_pixels,
            atlas_size,
            *origin,
            pad,
        );
    }
}

/// The levels after `atlas_pixels` whole, with each mipped sprite's level 0
/// drawn over `atlas_pixels` unless it is empty.
#[cfg(test)]
fn build_mip_chain(
    atlas_pixels: Vec<u8>,
    (atlas_size, atlas_height): (u32, u32),
    mip_level: u32,
    sources: &mut [Source],
    placements: &HashMap<String, Option<(u32, u32)>>,
    missing: (u32, u32),
) -> Vec<Vec<u8>> {
    let pad = sprite_padding(mip_level, true);
    let mut levels = Vec::with_capacity((mip_level + 1) as usize);
    levels.push(atlas_pixels);
    for level in 1..=mip_level {
        levels.push(vec![
            0;
            util::rgba_len(
                atlas_size >> level,
                atlas_height >> level
            )
        ]);
    }

    let missing_mips = generate_rgba_mips(
        missing_tile_rgba(),
        MISSING_TILE,
        MISSING_TILE,
        mip_level,
        MipmapStrategy::Mean,
        0.0,
    );
    for level in 1..=mip_level {
        copy_rect_rgba(
            &missing_mips[level as usize],
            MISSING_TILE >> level,
            MISSING_TILE >> level,
            &mut levels[level as usize],
            atlas_size >> level,
            (missing.0 >> level, missing.1 >> level),
            pad >> level,
        );
    }

    // Eternal: each sprite's mip chain is independent, so they are made on
    // every core. The collect keeps `sources`' order and the copies below run
    // in it, so the atlas bytes are the same as a sequential build.
    let jobs: Vec<(usize, u32, u32)> = sources
        .iter()
        .enumerate()
        .filter(|(_, source)| source.mip_source.is_some())
        .filter_map(|(i, source)| {
            let &(x, y) = placements.get(source.name.as_str())?.as_ref()?;
            Some((i, x, y))
        })
        .collect();
    let built: Vec<SpriteLevels> = {
        use rayon::prelude::*;
        let sources: &[Source] = sources;
        jobs.par_iter()
            .map(|&(i, _, _)| sprite_levels(&sources[i], mip_level))
            .collect()
    };
    for ((i, x, y), (initial, animation)) in jobs.into_iter().zip(built) {
        let source = &mut sources[i];
        if let (Some(slot), Some(pixels)) = (&mut source.animation, animation) {
            slot.pixels = pixels;
        }
        for (level, frame) in initial.into_iter().enumerate() {
            let level = level as u32;
            // Eternal: an empty level 0 was uploaded already.
            if levels[level as usize].is_empty() {
                continue;
            }
            copy_rect_rgba(
                &frame,
                source.w >> level,
                source.h >> level,
                &mut levels[level as usize],
                atlas_size >> level,
                (x >> level, y >> level),
                pad >> level,
            );
        }
    }

    levels
}

/// A mipped sprite's first frame shown at every level, level 0 first, and
/// each unique frame's levels when it animates.
type SpriteLevels = (Vec<Vec<u8>>, Option<Vec<Vec<Vec<u8>>>>);

/// [`SpriteLevels`] of `source`, which has a [`MipSource`]. Its mips come
/// from its own image alone, never from its neighbours in the atlas: any
/// rows of any level can be drawn without the rest.
fn sprite_levels(source: &Source, mip_level: u32) -> SpriteLevels {
    let mip_source = source.mip_source.as_ref().expect("a mipped sprite");
    let layout = &mip_source.animation;
    let full_mips = generate_rgba_mips(
        source.full_data().to_vec(),
        mip_source.full_width,
        mip_source.full_height,
        mip_level,
        mip_source.strategy,
        mip_source.alpha_cutoff_bias,
    );
    let frame_levels = |frame| -> Vec<Vec<u8>> {
        (0..=mip_level)
            .map(|level| {
                extract_frame_rgba_at_mip(
                    &full_mips[level as usize],
                    mip_source.full_width >> level,
                    layout,
                    frame,
                    level,
                )
            })
            .collect()
    };
    let animation = source.animation.is_some().then(|| {
        layout
            .unique_frames
            .iter()
            .map(|&frame| frame_levels(frame))
            .collect()
    });
    (frame_levels(layout.initial_display_frame), animation)
}

/// Eternal: draws every level of the atlas `band_rows` level-0 rows at a
/// time, top to bottom, and hands each band to `emit(first_row, levels)`:
/// `levels[l]` holds level `l`'s rows `first_row >> l..end_row >> l`, its
/// whole width. Each mipped animated sprite's levels go to its animation.
///
/// The bytes are those the whole levels had: the missing tile, then every
/// sprite's own pixels at level 0, then every mipped sprite's levels, each
/// in `sources`' order (so a sprite overlapping another, which only the
/// missing tile does past the size cap, covers it as before), over zeros
/// where nothing is. A sprite's levels are made when a band first reaches
/// it and dropped after the last, so only the sprites near one band are
/// held, not every sprite's levels at once.
fn draw_levels_in_bands(
    (atlas_size, atlas_height): (u32, u32),
    mip_level: u32,
    sources: &mut [Source],
    placements: &HashMap<String, Option<(u32, u32)>>,
    missing: (u32, u32),
    band_rows: u32,
    mut emit: impl FnMut(u32, &[Vec<u8>]) -> Result<(), String>,
) -> Result<(), String> {
    let pad = sprite_padding(mip_level, true);
    let missing_mips = generate_rgba_mips(
        missing_tile_rgba(),
        MISSING_TILE,
        MISSING_TILE,
        mip_level,
        MipmapStrategy::Mean,
        0.0,
    );
    let placed: Vec<(usize, u32, u32)> = sources
        .iter()
        .enumerate()
        .filter_map(|(i, source)| {
            let &(x, y) = placements.get(source.name.as_str())?.as_ref()?;
            Some((i, x, y))
        })
        .collect();
    // The rows of `level` a mipped sprite at `y` covers, padding included.
    let rows = |source: &Source, y: u32, level: u32| {
        let top = (y >> level) - (pad >> level);
        (top, top + (source.h >> level) + 2 * (pad >> level))
    };
    // Each held sprite's row and levels, by its index in `sources`.
    let mut held: HashMap<usize, (u32, Vec<Vec<u8>>)> = HashMap::new();
    let mut first_row = 0;
    while first_row < atlas_height {
        let end_row = (first_row + band_rows.max(1)).min(atlas_height);
        let band = |level: u32| (first_row >> level, end_row >> level);
        let reached: Vec<(usize, u32)> = placed
            .iter()
            .filter(|&&(i, _, y)| {
                sources[i].mip_source.is_some()
                    && !held.contains_key(&i)
                    && (0..=mip_level).any(|level| {
                        let (top, bottom) = rows(&sources[i], y, level);
                        let (from, to) = band(level);
                        top < to && bottom > from
                    })
            })
            .map(|&(i, _, y)| (i, y))
            .collect();
        // Made on every core; the order they're drawn in is `placed`'s.
        let made: Vec<SpriteLevels> = {
            use rayon::prelude::*;
            let sources: &[Source] = sources;
            reached
                .par_iter()
                .map(|&(i, _)| sprite_levels(&sources[i], mip_level))
                .collect()
        };
        for ((i, y), (initial, animation)) in reached.into_iter().zip(made) {
            if let (Some(slot), Some(pixels)) = (&mut sources[i].animation, animation) {
                slot.pixels = pixels;
            }
            held.insert(i, (y, initial));
        }

        let levels: Vec<Vec<u8>> = (0..=mip_level)
            .map(|level| {
                let width = atlas_size >> level;
                let (from, to) = band(level);
                let mut pixels = vec![0; util::rgba_len(width, to - from)];
                let mut draw = |image: &[u8], w: u32, h: u32, (x, y): (u32, u32), pad: u32| {
                    copy_rect_rgba_rows(image, w, h, &mut pixels, width, from, (x, y), pad);
                };
                draw(
                    &missing_mips[level as usize],
                    MISSING_TILE >> level,
                    MISSING_TILE >> level,
                    (missing.0 >> level, missing.1 >> level),
                    pad >> level,
                );
                if level == 0 {
                    for &(i, x, y) in &placed {
                        let source = &sources[i];
                        draw(
                            &source.data,
                            source.w,
                            source.h,
                            (x, y),
                            source.padding(mip_level),
                        );
                    }
                }
                for &(i, x, y) in &placed {
                    let Some((_, sprite)) = held.get(&i) else {
                        continue;
                    };
                    let source = &sources[i];
                    draw(
                        &sprite[level as usize],
                        source.w >> level,
                        source.h >> level,
                        (x >> level, y >> level),
                        pad >> level,
                    );
                }
                pixels
            })
            .collect();
        emit(first_row, &levels)?;
        drop(levels);
        // Later bands start at this one's end at every level.
        held.retain(|&i, (y, _)| {
            (0..=mip_level).any(|level| rows(&sources[i], *y, level).1 > band(level).1)
        });
        first_row = end_row;
    }
    Ok(())
}

fn extract_frame_rgba_at_mip(
    data: &[u8],
    full_width: u32,
    layout: &AnimationLayout,
    frame: u32,
    level: u32,
) -> Vec<u8> {
    let frame_width = layout.frame_width >> level;
    let frame_height = layout.frame_height >> level;
    let frame_x = frame % layout.frames_per_row;
    let frame_y = frame / layout.frames_per_row;
    extract_rect_rgba(
        data,
        full_width,
        frame_x * frame_width,
        frame_y * frame_height,
        frame_width,
        frame_height,
    )
}

fn extract_rect_rgba(
    data: &[u8],
    full_width: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let copy_bytes = width as usize * 4;
    let mut output = Vec::with_capacity(util::rgba_len(width, height));
    for row in y..y + height {
        let start = util::rgba_offset(x, row, full_width);
        output.extend_from_slice(&data[start..start + copy_bytes]);
    }
    output
}

/// Writes a `width` x `height` image at `(x, y)` with a `pad` texel border
/// that repeats its edge texels, as vanilla's clamp-to-edge sprite blit fills
/// the padding (`animate_sprite.vsh`).
fn copy_rect_rgba(
    source: &[u8],
    width: u32,
    height: u32,
    destination: &mut [u8],
    destination_width: u32,
    origin: (u32, u32),
    pad: u32,
) {
    copy_rect_rgba_rows(
        source,
        width,
        height,
        destination,
        destination_width,
        0,
        origin,
        pad,
    );
}

/// Eternal: [`copy_rect_rgba`] into a band of an image: `destination` holds
/// the image's rows from `first_row`, as many as fit, and only the padded
/// rect's rows among them are written.
#[allow(clippy::too_many_arguments)]
fn copy_rect_rgba_rows(
    source: &[u8],
    width: u32,
    height: u32,
    destination: &mut [u8],
    destination_width: u32,
    first_row: u32,
    (x, y): (u32, u32),
    pad: u32,
) {
    let row_bytes = width as usize * 4;
    let pad_bytes = pad as usize * 4;
    let held_rows = (destination.len() / util::rgba_len(destination_width, 1)) as u32;
    // Rows of the padded rect, counted from its top.
    let top = y - pad;
    let from = first_row.saturating_sub(top);
    let to = (height + 2 * pad).min((first_row + held_rows).saturating_sub(top));
    for row in from..to {
        let src_row = row.saturating_sub(pad).min(height - 1) as usize;
        let src = &source[src_row * row_bytes..][..row_bytes];
        let dst = util::rgba_offset(x - pad, top + row - first_row, destination_width);
        let (left, rest) = destination[dst..][..row_bytes + 2 * pad_bytes].split_at_mut(pad_bytes);
        let (middle, right) = rest.split_at_mut(row_bytes);
        middle.copy_from_slice(src);
        for texel in left.as_chunks_mut::<4>().0 {
            texel.copy_from_slice(&src[..4]);
        }
        for texel in right.as_chunks_mut::<4>().0 {
            texel.copy_from_slice(&src[row_bytes - 4..]);
        }
    }
}

/// `source` with a `pad` texel edge-repeating border, as its own image.
#[cfg(test)]
fn padded_rgba(source: &[u8], width: u32, height: u32, pad: u32) -> Vec<u8> {
    let padded_width = width + 2 * pad;
    let mut out = vec![0; util::rgba_len(padded_width, height + 2 * pad)];
    copy_rect_rgba(
        source,
        width,
        height,
        &mut out,
        padded_width,
        (pad, pad),
        pad,
    );
    out
}

/// Vanilla `Stitcher`'s padding with anisotropic filtering off, which Pomme
/// doesn't offer yet. Only the block sheet is mipped; the others stitch at
/// mip level 0.
fn sprite_padding(mip_level: u32, mipped: bool) -> u32 {
    if mipped { 1 << mip_level } else { 1 }
}

/// Vanilla `MissingTextureAtlasSprite.generateMissingImage`.
fn missing_tile_rgba() -> Vec<u8> {
    (0..MISSING_TILE * MISSING_TILE)
        .flat_map(|i| {
            let (px, py) = (i % MISSING_TILE, i / MISSING_TILE);
            if (py < MISSING_TILE / 2) ^ (px < MISSING_TILE / 2) {
                [248, 0, 248, 255]
            } else {
                [0, 0, 0, 255]
            }
        })
        .collect()
}

/// The strategy `requested` resolves to, with level 0's fully transparent
/// texels filled as it wants before any level is made from it.
fn prepare_level_zero(
    level_zero: &mut [u8],
    width: u32,
    height: u32,
    requested: MipmapStrategy,
) -> MipmapStrategy {
    let strategy = match requested {
        MipmapStrategy::Auto if has_fully_transparent_texel(level_zero) => MipmapStrategy::Cutout,
        MipmapStrategy::Auto => MipmapStrategy::Mean,
        strategy => strategy,
    };
    match strategy {
        MipmapStrategy::Cutout | MipmapStrategy::StrictCutout => {
            solidify_transparent_rgb(level_zero, width, height)
        }
        MipmapStrategy::DarkCutout => {
            fill_transparent_rgb_with_dark_color(level_zero, width, height)
        }
        MipmapStrategy::Auto | MipmapStrategy::Mean => {}
    }
    strategy
}

fn generate_rgba_mips(
    mut level_zero: Vec<u8>,
    width: u32,
    height: u32,
    mip_level: u32,
    requested_strategy: MipmapStrategy,
    alpha_cutoff_bias: f32,
) -> Vec<Vec<u8>> {
    let strategy = prepare_level_zero(&mut level_zero, width, height, requested_strategy);

    let cutout_ref = match strategy {
        MipmapStrategy::StrictCutout => 0.3,
        MipmapStrategy::Cutout | MipmapStrategy::DarkCutout => 0.5,
        MipmapStrategy::Auto | MipmapStrategy::Mean => 0.0,
    };
    let is_cutout = matches!(
        strategy,
        MipmapStrategy::Cutout | MipmapStrategy::StrictCutout | MipmapStrategy::DarkCutout
    );
    let original_coverage = if is_cutout {
        alpha_test_coverage(&level_zero, width, height, cutout_ref, 1.0)
    } else {
        0.0
    };

    let mut levels = vec![level_zero];
    let mut current_width = width;
    let mut current_height = height;
    for _ in 1..=mip_level {
        let next_width = current_width >> 1;
        let next_height = current_height >> 1;
        let previous = levels.last().unwrap();
        let mut next = vec![0; util::rgba_len(next_width, next_height)];
        for y in 0..next_height {
            for x in 0..next_width {
                let mut pixels = [[0u8; 4]; 4];
                for (index, (ox, oy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                    let src = util::rgba_offset(x * 2 + ox, y * 2 + oy, current_width);
                    pixels[index].copy_from_slice(&previous[src..src + 4]);
                }
                let color = if strategy == MipmapStrategy::DarkCutout {
                    darkened_alpha_blend(pixels)
                } else {
                    mean_linear(pixels)
                };
                let dst = util::rgba_offset(x, y, next_width);
                next[dst..dst + 4].copy_from_slice(&color);
            }
        }
        if is_cutout {
            scale_alpha_to_coverage(
                &mut next,
                next_width,
                next_height,
                original_coverage,
                cutout_ref,
                alpha_cutoff_bias,
            );
        }
        levels.push(next);
        current_width = next_width;
        current_height = next_height;
    }
    levels
}

fn has_fully_transparent_texel(data: &[u8]) -> bool {
    data.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 0)
}

fn srgb_to_linear_10(channel: u8) -> u16 {
    static TABLE: std::sync::OnceLock<[u16; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|index| {
            let x = index as f32 / 255.0;
            let linear = if x >= 0.04045 {
                (((f64::from(x) + 0.055) / 1.055).powf(2.4)) as f32
            } else {
                x / 12.92
            };
            (linear * 1023.0).round() as u16
        })
    })[channel as usize]
}

fn linear_10_to_srgb(channel: u16) -> u8 {
    static TABLE: std::sync::OnceLock<[u8; 1024]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|index| {
            let x = index as f32 / 1023.0;
            let srgb = if x >= 0.0031308 {
                (1.055 * f64::from(x).powf(1.0 / 2.4) - 0.055) as f32
            } else {
                12.92 * x
            };
            (srgb * 255.0).round().clamp(0.0, 255.0) as u8
        })
    })[usize::from(channel)]
}

fn mean_linear(pixels: [[u8; 4]; 4]) -> [u8; 4] {
    let mut output = [0u8; 4];
    for channel in 0..3 {
        let linear_sum: u32 = pixels
            .iter()
            .map(|pixel| u32::from(srgb_to_linear_10(pixel[channel])))
            .sum();
        output[channel] = linear_10_to_srgb((linear_sum / 4) as u16);
    }
    output[3] = (pixels.iter().map(|pixel| u32::from(pixel[3])).sum::<u32>() / 4) as u8;
    output
}

fn darkened_alpha_blend(pixels: [[u8; 4]; 4]) -> [u8; 4] {
    let mut totals = [0.0f32; 4];
    for pixel in pixels {
        if pixel[3] == 0 {
            continue;
        }
        for channel in 0..4 {
            totals[channel] += f32::from(srgb_to_linear_10(pixel[channel])) / 1023.0;
        }
    }
    std::array::from_fn(|channel| {
        let linear = totals[channel] / 4.0;
        linear_10_to_srgb((linear * 1023.0).floor() as u16)
    })
}

fn alpha_test_coverage(
    data: &[u8],
    width: u32,
    height: u32,
    alpha_ref: f32,
    alpha_scale: f32,
) -> f32 {
    if width <= 1 || height <= 1 {
        return f32::NAN;
    }
    let mut coverage = 0.0;
    for y in 0..height - 1 {
        for x in 0..width - 1 {
            let alpha_at = |px: u32, py: u32| {
                let index = util::rgba_offset(px, py, width) + 3;
                (f32::from(data[index]) / 255.0 * alpha_scale).clamp(0.0, 1.0)
            };
            let a00 = alpha_at(x, y);
            let a10 = alpha_at(x + 1, y);
            let a01 = alpha_at(x, y + 1);
            let a11 = alpha_at(x + 1, y + 1);
            let mut texel_coverage = 0.0;
            for sy in 0..4 {
                let fy = (sy as f32 + 0.5) / 4.0;
                for sx in 0..4 {
                    let fx = (sx as f32 + 0.5) / 4.0;
                    let alpha = a00 * (1.0 - fx) * (1.0 - fy)
                        + a10 * fx * (1.0 - fy)
                        + a01 * (1.0 - fx) * fy
                        + a11 * fx * fy;
                    if alpha > alpha_ref {
                        texel_coverage += 1.0;
                    }
                }
            }
            coverage += texel_coverage / 16.0;
        }
    }
    coverage / ((width - 1) * (height - 1)) as f32
}

fn scale_alpha_to_coverage(
    data: &mut [u8],
    width: u32,
    height: u32,
    desired_coverage: f32,
    alpha_ref: f32,
    alpha_cutoff_bias: f32,
) {
    let mut min_scale = 0.0;
    let mut max_scale = 4.0;
    let mut scale = 1.0;
    let mut best_scale = 1.0;
    let mut best_error = f32::MAX;
    for _ in 0..5 {
        let current_coverage = alpha_test_coverage(data, width, height, alpha_ref, scale);
        let error = (current_coverage - desired_coverage).abs();
        if error < best_error {
            best_error = error;
            best_scale = scale;
        }
        if current_coverage < desired_coverage {
            min_scale = scale;
        } else if current_coverage > desired_coverage {
            max_scale = scale;
        } else {
            break;
        }
        scale = (min_scale + max_scale) * 0.5;
    }
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha =
            (f32::from(pixel[3]) / 255.0 * best_scale + alpha_cutoff_bias + 0.025).clamp(0.0, 1.0);
        pixel[3] = (alpha * 255.0).floor() as u8;
    }
}

fn solidify_transparent_rgb(data: &mut [u8], width: u32, height: u32) {
    use std::collections::VecDeque;

    let len = (width * height) as usize;
    let mut nearest = vec![[0u8; 3]; len];
    let mut distances = vec![u32::MAX; len];
    let mut queue = VecDeque::new();
    for x in 0..width {
        for y in 0..height {
            let index = (y * width + x) as usize;
            let pixel = &data[index * 4..index * 4 + 4];
            if pixel[3] != 0 {
                distances[index] = 0;
                nearest[index].copy_from_slice(&pixel[..3]);
                queue.push_back((x, y));
            }
        }
    }
    while let Some((x, y)) = queue.pop_front() {
        let index = (y * width + x) as usize;
        for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
            let nx = x as i32 + dx;
            let ny = y as i32 + dy;
            if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                continue;
            }
            let neighbor = (ny as u32 * width + nx as u32) as usize;
            if distances[neighbor] <= distances[index] + 1 {
                continue;
            }
            distances[neighbor] = distances[index] + 1;
            nearest[neighbor] = nearest[index];
            queue.push_back((nx as u32, ny as u32));
        }
    }
    for index in 0..len {
        if data[index * 4 + 3] == 0 {
            data[index * 4..index * 4 + 3].copy_from_slice(&nearest[index]);
        }
    }
}

fn fill_transparent_rgb_with_dark_color(data: &mut [u8], width: u32, height: u32) {
    let mut darkest = [255u8; 3];
    let mut min_brightness = u32::MAX;
    for x in 0..width {
        for y in 0..height {
            let index = util::rgba_offset(x, y, width);
            let pixel = &data[index..index + 4];
            if pixel[3] == 0 {
                continue;
            }
            let brightness = u32::from(pixel[0]) + u32::from(pixel[1]) + u32::from(pixel[2]);
            if brightness < min_brightness {
                min_brightness = brightness;
                darkest.copy_from_slice(&pixel[..3]);
            }
        }
    }
    let dark = [
        (u16::from(darkest[0]) * 3 / 4) as u8,
        (u16::from(darkest[1]) * 3 / 4) as u8,
        (u16::from(darkest[2]) * 3 / 4) as u8,
    ];
    for pixel in data.as_chunks_mut::<4>().0 {
        if pixel[3] == 0 {
            pixel[..3].copy_from_slice(&dark);
        }
    }
}

fn pixel_region(x: u32, y: u32, w: u32, h: u32, (width, height): (u32, u32)) -> AtlasRegion {
    let (sw, sh) = (width as f32, height as f32);
    let u_min = x as f32 / sw;
    let v_min = y as f32 / sh;
    let u_max = (x + w) as f32 / sw;
    let v_max = (y + h) as f32 / sh;
    AtlasRegion {
        // Vanilla maps the complete sprite rectangle. Terrain no longer needs
        // a synthetic inset because it carries the integer rectangle through
        // to the shader instead of quantising atlas-boundary UVs to u16.
        u_min,
        v_min,
        u_max,
        v_max,
        pixel_rect: [x, y, w, h],
        // Filled in by the caller from the sprite's texels; the missing tile is
        // a solid checker at index 0, so these are its values.
        sprite: 0,
        opaque: true,
        translucent: false,
    }
}

/// `(opaque, translucent)` over every texel of an RGBA image: opaque when all
/// alphas are 255, translucent when any alpha lies strictly between 0 and 255.
/// Conservative for the solid pass: any transparency routes the sprite to the
/// cutout pass, so a hole never renders solid.
fn sprite_transparency(data: &[u8]) -> (bool, bool) {
    data.as_chunks::<4>()
        .0
        .iter()
        .fold((true, false), |(opaque, translucent), px| {
            (
                opaque && px[3] == 255,
                translucent || (px[3] != 0 && px[3] != 255),
            )
        })
}

#[cfg(test)]
mod tests {
    use eternal_resources::test_util::test_temp_dir;

    use super::*;

    #[test]
    fn texture_ids_find_the_region_their_name_does() {
        let built = TextureId::intern("test/region_before_build");
        assert_eq!(TextureId::intern("test/region_before_build"), built);
        assert_eq!(built.name(), "test/region_before_build");

        let missing = pixel_region(0, 0, 1, 1, (16, 16));
        let named = pixel_region(4, 4, 4, 4, (16, 16));
        let late_named = pixel_region(8, 8, 4, 4, (16, 16));
        let regions = HashMap::from([
            ("test/region_before_build".to_owned(), named),
            ("test/region_after_build".to_owned(), late_named),
        ]);
        let uv_map = AtlasUVMap::new(regions, HashMap::new(), HashMap::new(), Vec::new(), missing);
        // Interned after the map was built: found through the name instead.
        let late = TextureId::intern("test/region_after_build");
        assert_eq!(uv_map.region(built).pixel_rect, named.pixel_rect);
        assert_eq!(uv_map.region(late).pixel_rect, late_named.pixel_rect);
    }
    fn alpha_index(x: usize, y: usize, width: usize) -> usize {
        (y * width + x) * 4 + 3
    }

    #[test]
    fn pixel_region_uses_exact_sprite_bounds() {
        let region = pixel_region(32, 48, 16, 16, (256, 256));
        assert_eq!(region.pixel_rect, [32, 48, 16, 16]);
        assert_eq!(region.u_min, 32.0 / 256.0);
        assert_eq!(region.v_min, 48.0 / 256.0);
        assert_eq!(region.u_max, 48.0 / 256.0);
        assert_eq!(region.v_max, 64.0 / 256.0);
    }

    fn solid_source(name: &str, width: u32, height: u32, color: [u8; 4]) -> Source {
        let mut data = vec![0; (width * height * 4) as usize];
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&color);
        }
        let (opaque, translucent) = sprite_transparency(&data);
        Source {
            name: name.to_string(),
            data: data.clone(),
            w: width,
            h: height,
            opaque,
            translucent,
            alpha_mask: None,
            mip_source: Some(MipSource {
                full_data: data,
                full_width: width,
                full_height: height,
                animation: static_animation_layout(width, height),
                strategy: MipmapStrategy::Mean,
                alpha_cutoff_bias: 0.0,
            }),
            animation: None,
        }
    }

    /// Each sprite fills its padded cell at every level, so a sample just
    /// past its edge never reaches a neighbour.
    #[test]
    fn mips_and_padding_stay_within_sprite_cells() {
        const SIZE: u32 = 256;
        let pad = sprite_padding(MAX_MIP_LEVEL, true);
        let mut sources = [
            solid_source("red", 16, 16, [255, 0, 0, 255]),
            solid_source("blue", 16, 16, [0, 0, 255, 255]),
        ];
        let placements = HashMap::from([
            ("red".to_string(), Some((64, 16))),
            ("blue".to_string(), Some((112, 16))),
        ]);
        // Bands that end inside the sprites' cells.
        let chain = banded_levels(
            (SIZE, SIZE),
            MAX_MIP_LEVEL,
            &mut sources,
            &placements,
            (16, 16),
            24,
        );

        assert_eq!(chain.len(), (MAX_MIP_LEVEL + 1) as usize);
        for (level, pixels) in (0..).zip(&chain) {
            let size = SIZE >> level;
            assert_eq!(pixels.len(), (size * size * 4) as usize);
            let level_pad = pad >> level;
            for (source, color) in sources.iter().zip([[255u8, 0, 0, 255], [0, 0, 255, 255]]) {
                let (x, y) = placements[&source.name].unwrap();
                let (dx, dy) = ((x >> level) - level_pad, (y >> level) - level_pad);
                let (width, height) = (
                    (source.w >> level) + 2 * level_pad,
                    (source.h >> level) + 2 * level_pad,
                );
                for py in dy..dy + height {
                    for px in dx..dx + width {
                        let i = ((py * size + px) * 4) as usize;
                        assert_eq!(&pixels[i..i + 4], &color, "level {level} at ({px}, {py})");
                    }
                }
            }
        }
    }

    /// The chain built one sprite at a time, as it was before the parallel
    /// build.
    fn build_mip_chain_sequential(
        atlas_pixels: Vec<u8>,
        (atlas_size, atlas_height): (u32, u32),
        mip_level: u32,
        sources: &mut [Source],
        placements: &HashMap<String, Option<(u32, u32)>>,
        missing: (u32, u32),
    ) -> Vec<Vec<u8>> {
        let pad = sprite_padding(mip_level, true);
        let mut levels = Vec::with_capacity((mip_level + 1) as usize);
        levels.push(atlas_pixels);
        for level in 1..=mip_level {
            levels.push(vec![
                0;
                util::rgba_len(
                    atlas_size >> level,
                    atlas_height >> level
                )
            ]);
        }

        let missing_mips = generate_rgba_mips(
            missing_tile_rgba(),
            MISSING_TILE,
            MISSING_TILE,
            mip_level,
            MipmapStrategy::Mean,
            0.0,
        );
        for level in 1..=mip_level {
            copy_rect_rgba(
                &missing_mips[level as usize],
                MISSING_TILE >> level,
                MISSING_TILE >> level,
                &mut levels[level as usize],
                atlas_size >> level,
                (missing.0 >> level, missing.1 >> level),
                pad >> level,
            );
        }

        for source in sources {
            let Some(Some((x, y))) = placements.get(source.name.as_str()) else {
                continue;
            };
            let Some(mip_source) = &source.mip_source else {
                continue;
            };
            let layout = &mip_source.animation;
            let full_mips = generate_rgba_mips(
                source.full_data().to_vec(),
                mip_source.full_width,
                mip_source.full_height,
                mip_level,
                mip_source.strategy,
                mip_source.alpha_cutoff_bias,
            );
            let frame_levels = |frame| -> Vec<Vec<u8>> {
                (0..=mip_level)
                    .map(|level| {
                        extract_frame_rgba_at_mip(
                            &full_mips[level as usize],
                            mip_source.full_width >> level,
                            layout,
                            frame,
                            level,
                        )
                    })
                    .collect()
            };
            if let Some(animation) = &mut source.animation {
                animation.pixels = layout
                    .unique_frames
                    .iter()
                    .map(|&frame| frame_levels(frame))
                    .collect();
            }
            for (level, frame) in frame_levels(layout.initial_display_frame)
                .into_iter()
                .enumerate()
            {
                let level = level as u32;
                copy_rect_rgba(
                    &frame,
                    source.w >> level,
                    source.h >> level,
                    &mut levels[level as usize],
                    atlas_size >> level,
                    (x >> level, y >> level),
                    pad >> level,
                );
            }
        }

        levels
    }

    /// Eternal: the mip chain's bytes (every level, and every animation
    /// frame's levels) are those of the one-sprite-at-a-time build.
    #[test]
    fn mip_chain_bytes_do_not_depend_on_threads() {
        const SIZE: u32 = 512;
        let make = random_sources;
        let (mut sources, placements) = make();
        let (mut reference_sources, _) = make();
        let pixels = || vec![0; (SIZE * SIZE * 4) as usize];
        let chain = build_mip_chain(
            pixels(),
            (SIZE, SIZE),
            MAX_MIP_LEVEL,
            &mut sources,
            &placements,
            (480, 480),
        );
        let reference = build_mip_chain_sequential(
            pixels(),
            (SIZE, SIZE),
            MAX_MIP_LEVEL,
            &mut reference_sources,
            &placements,
            (480, 480),
        );
        assert!(chain == reference, "atlas mip levels differ");
        assert_same_animations(&sources, &reference_sources);
    }

    /// Every animated sprite's levels are the same in both.
    fn assert_same_animations(sources: &[Source], reference: &[Source]) {
        let mut animated = 0;
        for (a, b) in sources.iter().zip(reference) {
            assert_eq!(
                a.animation.as_ref().map(|x| &x.pixels),
                b.animation.as_ref().map(|x| &x.pixels),
                "{}",
                a.name
            );
            animated += usize::from(a.animation.is_some());
        }
        assert!(animated > 0);
    }

    /// 48 mipped sprites in a 512x512 atlas, 64 texels apart, of random
    /// opaque, cut-out and clear texels, every fifth animated.
    fn random_sources() -> (Vec<Source>, HashMap<String, Option<(u32, u32)>>) {
        let mut seed = 0x2545_f491_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut sources = Vec::new();
        let mut placements = HashMap::new();
        for i in 0..48u32 {
            let (w, h) = if i % 3 == 0 { (32, 32) } else { (16, 16) };
            let name = format!("s{i}");
            let frames = if i % 5 == 0 { 4 } else { 1 };
            let mut source = solid_source(&name, w, h * frames, [0; 4]);
            source.h = h;
            let mip = source.mip_source.as_mut().unwrap();
            for texel in mip.full_data.as_chunks_mut::<4>().0 {
                let r = next();
                // A mix of opaque, cut-out and clear texels.
                let a = if r & 3 == 0 { 0 } else { 255 };
                *texel = [(r >> 8) as u8, (r >> 16) as u8, (r >> 24) as u8, a];
            }
            mip.strategy = [
                MipmapStrategy::Mean,
                MipmapStrategy::Cutout,
                MipmapStrategy::DarkCutout,
                MipmapStrategy::Auto,
            ][(i % 4) as usize];
            if frames > 1 {
                let meta = AnimationMetadata {
                    width: Some(w),
                    height: Some(h),
                    frames: None,
                    frametime: Some(2),
                    interpolate: None,
                };
                let layout = animation_layout_from_metadata(Some(&meta), w, h * frames).unwrap();
                source.animation = SpriteAnimation::new(&mip.full_data, w, &layout);
                assert!(source.animation.is_some());
                mip.animation = layout;
            }
            source.data = extract_frame_rgba(&mip.full_data, w, &mip.animation, 0);
            placements.insert(name, Some(((i % 8) * 64 + 16, (i / 8) * 64 + 16)));
            sources.push(source);
        }
        (sources, placements)
    }

    /// Eternal: the levels whole, as the atlas drew them before it drew
    /// bands: level 0 as `build_cpu` drew it with its mipped sprites redrawn,
    /// then the mip chain.
    fn whole_levels(
        (atlas_size, atlas_height): (u32, u32),
        mip_level: u32,
        sources: &mut [Source],
        placements: &HashMap<String, Option<(u32, u32)>>,
        missing: (u32, u32),
    ) -> Vec<Vec<u8>> {
        let mut level_zero = vec![0; util::rgba_len(atlas_size, atlas_height)];
        copy_rect_rgba(
            &missing_tile_rgba(),
            MISSING_TILE,
            MISSING_TILE,
            &mut level_zero,
            atlas_size,
            missing,
            sprite_padding(mip_level, true),
        );
        for source in sources.iter() {
            if let Some(Some(origin)) = placements.get(source.name.as_str()) {
                copy_rect_rgba(
                    &source.data,
                    source.w,
                    source.h,
                    &mut level_zero,
                    atlas_size,
                    *origin,
                    source.padding(mip_level),
                );
            }
        }
        redraw_level_zero(&mut level_zero, atlas_size, mip_level, sources, placements);
        let mut levels = build_mip_chain(
            Vec::new(),
            (atlas_size, atlas_height),
            mip_level,
            sources,
            placements,
            missing,
        );
        levels[0] = level_zero;
        levels
    }

    /// Eternal: [`draw_levels_in_bands`]' bands of `band_rows` rows, joined
    /// into whole levels.
    fn banded_levels(
        size: (u32, u32),
        mip_level: u32,
        sources: &mut [Source],
        placements: &HashMap<String, Option<(u32, u32)>>,
        missing: (u32, u32),
        band_rows: u32,
    ) -> Vec<Vec<u8>> {
        let mut levels = vec![Vec::new(); (mip_level + 1) as usize];
        let mut next_row = 0;
        draw_levels_in_bands(
            size,
            mip_level,
            sources,
            placements,
            missing,
            band_rows,
            |first_row, bands| {
                assert_eq!(first_row, next_row, "bands come top to bottom");
                next_row += (bands[0].len() / util::rgba_len(size.0, 1)) as u32;
                for (level, band) in levels.iter_mut().zip(bands) {
                    level.extend_from_slice(band);
                }
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(next_row, size.1, "the bands cover every row");
        levels
    }

    /// Eternal: drawn a band at a time, every level (and every animation
    /// frame's levels) has the bytes it had drawn whole, whatever the band:
    /// one row, one ending inside the sprites, or the whole atlas.
    #[test]
    fn levels_drawn_in_bands_match_the_whole_levels() {
        const SIZE: u32 = 512;
        let (mut reference_sources, placements) = random_sources();
        let reference = whole_levels(
            (SIZE, SIZE),
            MAX_MIP_LEVEL,
            &mut reference_sources,
            &placements,
            (480, 480),
        );
        for band_rows in [1, 16, 48, 100, SIZE] {
            let (mut sources, _) = random_sources();
            let levels = banded_levels(
                (SIZE, SIZE),
                MAX_MIP_LEVEL,
                &mut sources,
                &placements,
                (480, 480),
                band_rows,
            );
            for (level, (a, b)) in levels.iter().zip(&reference).enumerate() {
                assert!(a == b, "level {level} differs in bands of {band_rows}");
            }
            assert_same_animations(&sources, &reference_sources);
        }
    }

    #[test]
    fn padding_repeats_the_nearest_edge_texel() {
        let (a, b, c, d) = ([1, 1, 1, 1], [2, 2, 2, 2], [3, 3, 3, 3], [4, 4, 4, 4]);
        let padded = padded_rgba(&[a, b, c, d].concat(), 2, 2, 1);
        let rows: Vec<&[u8]> = padded.chunks(16).collect();
        assert_eq!(rows[0], [a, a, b, b].concat());
        assert_eq!(rows[1], [a, a, b, b].concat());
        assert_eq!(rows[2], [c, c, d, d].concat());
        assert_eq!(rows[3], [c, c, d, d].concat());
    }

    #[test]
    fn sprite_transparency_follows_vanilla_alpha_classes() {
        assert_eq!(
            sprite_transparency(&[0, 0, 0, 255, 0, 0, 0, 255]),
            (true, false)
        );
        assert_eq!(
            sprite_transparency(&[0, 0, 0, 255, 0, 0, 0, 0]),
            (false, false)
        );
        assert_eq!(
            sprite_transparency(&[0, 0, 0, 255, 0, 0, 0, 128]),
            (false, true)
        );
    }

    #[test]
    fn mean_mipmap_uses_linear_rgb() {
        let pixels = [
            [0, 0, 0, 255],
            [255, 255, 255, 255],
            [0, 0, 0, 255],
            [255, 255, 255, 255],
        ]
        .concat();
        let levels = generate_rgba_mips(pixels, 2, 2, 1, MipmapStrategy::Mean, 0.0);
        assert_eq!(levels[1], vec![187, 187, 187, 255]);
    }

    #[test]
    fn cutout_mipmap_keeps_transparent_rgb_filled() {
        let mut pixels = vec![0u8; 4 * 4 * 4];
        for y in 0..4 {
            for x in 0..2 {
                let i = ((y * 4 + x) * 4) as usize;
                pixels[i..i + 4].copy_from_slice(&[0, 255, 0, 255]);
            }
        }
        let levels = generate_rgba_mips(pixels, 4, 4, 1, MipmapStrategy::Cutout, 0.0);
        assert!(
            levels[0]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[1] == 255)
        );
        assert!(
            levels[1]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[1] == 255)
        );
    }

    #[test]
    fn auto_cutout_solidifies_level_zero_even_without_extra_mips() {
        let pixels = vec![255, 0, 0, 255, 0, 0, 0, 0];
        let levels = generate_rgba_mips(pixels, 2, 1, 0, MipmapStrategy::Auto, 0.0);
        assert_eq!(&levels[0][4..8], &[255, 0, 0, 0]);
    }

    #[test]
    fn dark_cutout_uses_darkened_opaque_color_for_empty_texels() {
        let pixels = vec![100, 80, 40, 255, 0, 0, 0, 0];
        let levels = generate_rgba_mips(pixels, 2, 1, 0, MipmapStrategy::DarkCutout, 0.0);
        assert_eq!(&levels[0][4..8], &[75, 60, 30, 0]);
    }

    #[test]
    fn dark_cutout_blend_matches_vanilla_float_accumulation() {
        let pixels = [
            [112, 146, 45, 255],
            [80, 105, 44, 255],
            [112, 146, 45, 255],
            [80, 105, 44, 255],
        ];
        assert_eq!(darkened_alpha_blend(pixels), [97, 128, 44, 255]);
    }

    #[test]
    fn effective_mip_level_matches_vanilla_sprite_divisibility_limit() {
        let sixteen = solid_source("sixteen", 16, 16, [255; 4]);
        let eighteen = solid_source("eighteen", 18, 18, [255; 4]);
        assert_eq!(effective_mip_level(&[sixteen]), 4);
        assert_eq!(effective_mip_level(&[eighteen]), 1);

        let mut item_eighteen = solid_source("item/custom", 18, 18, [255; 4]);
        item_eighteen.mip_source = None;
        assert_eq!(effective_mip_level(&[item_eighteen]), MAX_MIP_LEVEL);

        let mut particle_eight = solid_source("particle/glitter_0", 8, 8, [255; 4]);
        particle_eight.mip_source = None;
        let block_sixteen = solid_source("dirt", 16, 16, [255; 4]);
        assert_eq!(
            effective_mip_level(&[block_sixteen, particle_eight]),
            MAX_MIP_LEVEL
        );
    }

    #[test]
    fn odd_sized_block_sprite_populates_only_supported_mip_levels() {
        const SIZE: u32 = 64;
        let mut source = solid_source("odd", 18, 18, [17, 34, 51, 255]);
        let mip_level = effective_mip_level(std::slice::from_ref(&source));
        assert_eq!(mip_level, 1);
        let placements = HashMap::from([("odd".to_string(), Some((16, 16)))]);
        let chain = banded_levels(
            (SIZE, SIZE),
            mip_level,
            std::slice::from_mut(&mut source),
            &placements,
            (40, 40),
            6,
        );
        let level_one = &chain[1];
        let level_one_size = SIZE >> 1;
        let expected = mean_linear([[17, 34, 51, 255]; 4]);
        for y in 8..17 {
            for x in 8..17 {
                let index = ((y * level_one_size + x) * 4) as usize;
                assert_eq!(&level_one[index..index + 4], &expected);
            }
        }
    }

    #[test]
    fn texture_metadata_parses_mipmap_strategy_and_bias() {
        let metadata: TextureMetadataFile = serde_json::from_str(
            r#"{"texture":{"mipmap_strategy":"strict_cutout","alpha_cutoff_bias":0.1}}"#,
        )
        .unwrap();
        let texture = metadata.texture.unwrap();
        assert_eq!(texture.mipmap_strategy, MipmapStrategy::StrictCutout);
        assert!((texture.alpha_cutoff_bias - 0.1).abs() < f32::EPSILON);

        let mut pixels = [0, 0, 0, 128].repeat(4);
        scale_alpha_to_coverage(&mut pixels, 2, 2, 1.0, 0.5, texture.alpha_cutoff_bias);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 159)
        );
    }

    /// A `width`-wide strip of one-pixel-tall frames, frame `n` filled with
    /// `[n, n, n, 255]`.
    fn numbered_strip(width: u32, frames: u32) -> Vec<u8> {
        (0..frames)
            .flat_map(|frame| {
                (0..width).flat_map(move |_| [frame as u8, frame as u8, frame as u8, 255])
            })
            .collect()
    }

    /// Eternal: frames kept unpadded upload as the padded frames did, shown
    /// as they are or mixed.
    #[test]
    fn unpadded_frames_upload_with_their_padding() {
        let (a, b, c, d) = (
            [10u8, 20, 30, 255],
            [40, 50, 60, 255],
            [70, 80, 90, 255],
            [1, 2, 3, 4],
        );
        let first = [a, b, c, d].concat();
        let second = [d, c, b, a].concat();
        for interpolate in [false, true] {
            let mut sprite = animated_sprite(vec![(0, 2), (1, 2)], interpolate);
            (sprite.width, sprite.height, sprite.pad) = (4, 4, 1);
            sprite.animation.pixels = vec![vec![first.clone()], vec![second.clone()]];
            let mut scratch = Vec::new();
            assert_eq!(
                sprite.level_pixels(0, &mut scratch),
                padded_rgba(&first, 2, 2, 1)
            );
            sprite.tick();
            let mut expected = Vec::new();
            if interpolate {
                mix_rgba8(&first, &second, 500, &mut expected);
            } else {
                expected = first.clone();
            }
            assert_eq!(
                sprite.level_pixels(0, &mut scratch),
                padded_rgba(&expected, 2, 2, 1)
            );
            while sprite.premix_step() > 0 {}
            sprite.tick();
            assert_eq!(
                sprite.level_pixels(0, &mut scratch),
                padded_rgba(&second, 2, 2, 1)
            );
        }
    }

    /// Eternal: what was mixed ahead is what mixing at the tick gives.
    #[test]
    fn premixed_levels_match_mixing_at_the_tick() {
        let mut sprite = animated_sprite(vec![(0, 3), (1, 2)], true);
        sprite.animation.pixels = vec![
            vec![vec![10, 20, 30, 255, 0, 0, 0, 0], vec![1, 2, 3, 4]],
            vec![vec![200, 100, 50, 0, 9, 9, 9, 9], vec![250, 250, 250, 250]],
        ];
        let mut scratch = Vec::new();
        for _ in 0..12 {
            while sprite.premix_step() > 0 {}
            sprite.tick();
            for level in 0..2 {
                let ahead = sprite.level_pixels(level, &mut scratch).to_vec();
                let mut fresh = Vec::new();
                sprite.mix_level(sprite.frame, sprite.sub_frame, level, &mut fresh);
                assert_eq!(ahead, fresh);
                assert!(std::ptr::eq(
                    sprite.level_pixels(level, &mut scratch).as_ptr(),
                    sprite.premix[level].as_ptr()
                ));
            }
        }
    }

    fn animated_sprite(frames: Vec<(usize, u32)>, interpolate: bool) -> AnimatedSprite {
        AnimatedSprite {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            pad: 0,
            animation: SpriteAnimation {
                frames,
                interpolate,
                pixels: vec![vec![vec![0, 0, 0, 255]], vec![vec![255, 255, 255, 255]]],
            },
            frame: 0,
            sub_frame: 0,
            dirty: false,
            premix: Vec::new(),
            premix_for: None,
            premix_done: 0,
            queued: false,
            bank: None,
        }
    }

    /// Eternal: what the frame bank holds for a frame is what the CPU path
    /// uploads for it, at every level.
    #[test]
    fn banked_frames_are_the_uploaded_levels() {
        // A 4x4 sprite with a 2 texel border, two levels, three frames.
        let frame = |n: u8| -> Vec<Vec<u8>> {
            vec![
                (0..util::rgba_len(4, 4) as u8)
                    .map(|i| n * 80 + i)
                    .collect(),
                (0..util::rgba_len(2, 2) as u8)
                    .map(|i| n * 80 + 64 + i)
                    .collect(),
            ]
        };
        let mut sprite = animated_sprite(vec![(0, 1), (2, 2), (1, 1), (2, 1)], false);
        (sprite.width, sprite.height, sprite.pad) = (8, 8, 2);
        sprite.animation.pixels = vec![frame(0), frame(1), frame(2)];
        let mut bank = vec![0xAB; 7];
        sprite.write_frames(|pixels| bank.extend_from_slice(pixels));
        let slot = BankSlot {
            offset: 7,
            levels: sprite.levels(),
        };
        assert_eq!(slot.levels, 2);
        assert_eq!(bank.len() as u64, 7 + 3 * sprite.frame_bytes());
        let mut scratch = Vec::new();
        for _ in 0..10 {
            for level in 0..slot.levels {
                let at = sprite.bank_offset(slot, level) as usize;
                let uploaded = sprite.level_pixels(level as usize, &mut scratch).to_vec();
                assert_eq!(&bank[at..at + uploaded.len()], &uploaded[..]);
            }
            sprite.tick();
        }
    }

    /// Eternal: only unmixed sprites whose padding grows them at most 9/4
    /// go in the frame bank.
    #[test]
    fn bankable_sprites_are_unmixed_and_lightly_padded() {
        let bankable = |(width, height, pad): (u32, u32, u32), interpolate: bool| {
            let mut sprite = animated_sprite(vec![(0, 1), (1, 1)], interpolate);
            (sprite.width, sprite.height, sprite.pad) = (width, height, pad);
            sprite.bankable()
        };
        // Unmipped 16x16, one texel border.
        assert!(bankable((18, 18, 1), false));
        assert!(!bankable((18, 18, 1), true));
        // Mipped 16x16 and 32x32 with a 16 texel border: 9 and 4 times.
        assert!(!bankable((48, 48, 16), false));
        assert!(!bankable((64, 64, 16), false));
        // Mipped 64x64: 9/4.
        assert!(bankable((96, 96, 16), false));
    }

    #[test]
    fn animation_frames_take_their_time_or_the_default() {
        let metadata = AnimationMetadata {
            width: Some(1),
            height: Some(1),
            frames: Some(vec![
                AnimationFrameSpec::Index(1),
                AnimationFrameSpec::Timed {
                    index: 0,
                    time: Some(5),
                },
                AnimationFrameSpec::Timed {
                    index: 9,
                    time: None,
                },
            ]),
            frametime: Some(3),
            interpolate: Some(true),
        };
        let layout = animation_layout_from_metadata(Some(&metadata), 1, 2).unwrap();
        assert_eq!(
            layout.frames,
            [
                AnimationFrame { index: 1, time: 3 },
                AnimationFrame { index: 0, time: 5 },
            ]
        );
        assert!(layout.interpolate);

        let unlisted = AnimationMetadata {
            frames: None,
            frametime: None,
            interpolate: None,
            ..metadata
        };
        let layout = animation_layout_from_metadata(Some(&unlisted), 1, 2).unwrap();
        assert_eq!(
            layout.frames,
            [
                AnimationFrame { index: 0, time: 1 },
                AnimationFrame { index: 1, time: 1 },
            ]
        );
        assert!(!layout.interpolate);
    }

    #[test]
    fn sprite_animation_stores_each_unique_frame_once() {
        let metadata = AnimationMetadata {
            width: Some(1),
            height: Some(1),
            frames: Some(vec![
                AnimationFrameSpec::Index(2),
                AnimationFrameSpec::Index(0),
                AnimationFrameSpec::Index(2),
            ]),
            frametime: Some(4),
            interpolate: None,
        };
        let layout = animation_layout_from_metadata(Some(&metadata), 1, 3).unwrap();
        let animation = SpriteAnimation::new(&numbered_strip(1, 3), 1, &layout).unwrap();
        assert_eq!(animation.frames, [(0, 4), (1, 4), (0, 4)]);
        assert_eq!(
            animation.pixels,
            [vec![vec![2, 2, 2, 255]], vec![vec![0, 0, 0, 255]]]
        );

        let still = static_animation_layout(1, 1);
        assert!(SpriteAnimation::new(&numbered_strip(1, 1), 1, &still).is_none());
    }

    #[test]
    fn animation_tick_matches_vanilla_animation_state() {
        // Frames 0 (2 ticks), 1, 1, 0: a repeated frame index isn't a change.
        let mut sprite = animated_sprite(vec![(0, 2), (1, 1), (1, 1), (0, 1)], false);
        sprite.tick();
        assert_eq!(
            (sprite.frame, sprite.sub_frame, sprite.dirty),
            (0, 1, false)
        );
        sprite.tick();
        assert_eq!((sprite.frame, sprite.sub_frame, sprite.dirty), (1, 0, true));
        sprite.dirty = false;
        sprite.tick();
        assert_eq!((sprite.frame, sprite.dirty), (2, false));
        sprite.tick();
        assert_eq!((sprite.frame, sprite.dirty), (3, true));
        sprite.dirty = false;
        sprite.tick();
        assert_eq!((sprite.frame, sprite.dirty), (0, false));
        assert!(!sprite.needs_upload());
    }

    #[test]
    fn interpolated_frames_mix_by_thousandths_of_progress() {
        let mut sprite = animated_sprite(vec![(0, 3), (1, 3)], true);
        assert!(sprite.needs_upload());
        let mut scratch = Vec::new();
        assert_eq!(sprite.level_pixels(0, &mut scratch), [0, 0, 0, 255]);
        // 1/3 packs as 333 thousandths: 0.333 * 255 = 84.9.
        sprite.tick();
        assert_eq!(sprite.level_pixels(0, &mut scratch), [85, 85, 85, 255]);
        sprite.tick();
        assert_eq!(sprite.level_pixels(0, &mut scratch), [170, 170, 170, 255]);
        // The last frame mixes back toward the first.
        sprite.tick();
        sprite.tick();
        assert_eq!(sprite.level_pixels(0, &mut scratch), [170, 170, 170, 255]);
    }

    #[test]
    fn mipped_animation_levels_come_from_the_strip_mips() {
        let metadata = AnimationMetadata {
            width: Some(4),
            height: Some(4),
            frames: None,
            frametime: None,
            interpolate: None,
        };
        let layout = animation_layout_from_metadata(Some(&metadata), 4, 8).unwrap();
        // Frame 0 red, frame 1 blue.
        let strip: Vec<u8> = [[255, 0, 0, 255], [0, 0, 255, 255]]
            .into_iter()
            .flat_map(|color| std::iter::repeat_n(color, 16).flatten())
            .collect();
        let mut source = solid_source("anim", 4, 4, [255, 0, 0, 255]);
        let mip_source = source.mip_source.as_mut().unwrap();
        mip_source.full_data = strip.clone();
        mip_source.full_height = 8;
        mip_source.animation = layout.clone();
        source.animation = SpriteAnimation::new(&strip, 4, &layout);
        let mut sources = [source];
        let placements = HashMap::from([("anim".to_string(), Some((4, 4)))]);
        banded_levels((64, 64), 2, &mut sources, &placements, (20, 4), 8);

        let pixels = &sources[0].animation.as_ref().unwrap().pixels;
        assert_eq!(pixels[1].len(), 3);
        assert_eq!(pixels[1][1], [0, 0, 255, 255].repeat(4));
        assert_eq!(pixels[1][2], [0, 0, 255, 255]);
    }

    #[test]
    fn explicit_animation_initial_display_uses_first_listed_frame() {
        let metadata = AnimationMetadata {
            width: Some(2),
            height: Some(1),
            frames: Some(vec![
                AnimationFrameSpec::Index(2),
                AnimationFrameSpec::Index(0),
            ]),
            frametime: None,
            interpolate: None,
        };
        let layout = animation_layout_from_metadata(Some(&metadata), 4, 2).unwrap();
        assert_eq!(layout.initial_display_frame, 2);

        // Horizontal 2x1 frames laid out as [0, 1] / [2, 3]. Frame 2 starts
        // at the first two pixels of the second row.
        let mut rgba = vec![0_u8; 4 * 2 * 4];
        let frame_two_offset = 4 * 4;
        rgba[frame_two_offset..frame_two_offset + 4].copy_from_slice(&[9, 8, 7, 255]);
        let frame = extract_frame_rgba(&rgba, 4, &layout, layout.initial_display_frame);
        assert_eq!(&frame[..4], &[9, 8, 7, 255]);
    }

    #[test]
    fn generated_sprite_geometry_unions_unique_animation_frames() {
        let metadata = AnimationMetadata {
            width: None,
            height: None,
            frames: Some(vec![
                AnimationFrameSpec::Index(2),
                AnimationFrameSpec::Timed {
                    index: 0,
                    time: Some(5),
                },
                AnimationFrameSpec::Index(2),
            ]),
            frametime: None,
            interpolate: None,
        };
        let layout = animation_layout_from_metadata(Some(&metadata), 2, 6).unwrap();
        assert_eq!(layout.frame_width, 2);
        assert_eq!(layout.frame_height, 2);
        assert_eq!(layout.unique_frames, vec![2, 0]);
        assert_eq!(layout.initial_display_frame, 2);

        // Three vertically stacked 2x2 frames. Frame 2 contributes the
        // top-left pixel, frame 0 contributes the bottom-right pixel; repeated
        // frame 2 must not matter. The union mirrors vanilla getUniqueFrames().
        let mut data = vec![0u8; 2 * 6 * 4];
        data[(4 * 2 * 4) + 3] = 255;
        data[alpha_index(1, 1, 2)] = 255;
        let mask = sprite_alpha_mask_from_rgba(&data, 2, &layout);
        assert!(mask.is_opaque_in_any_frame(0, 0));
        assert!(mask.is_opaque_in_any_frame(1, 1));
        assert!(!mask.is_opaque_in_any_frame(1, 0));
        assert!(!mask.is_opaque_in_any_frame(0, 1));
    }

    #[test]
    fn generated_sprite_edges_are_unioned_per_animation_frame() {
        let mask = SpriteAlphaMask {
            width: 2,
            height: 1,
            frames: vec![vec![true, false], vec![false, true]],
        };

        // Each source pixel is exposed toward the other in one animation
        // frame. OR-ing the frames into one opacity bitmap would incorrectly
        // erase both of these vanilla side faces.
        assert!(mask.has_exposed_edge(0, 0, 1, 0));
        assert!(mask.has_exposed_edge(1, 0, 0, 0));
    }

    #[test]
    fn single_valid_animation_frame_falls_back_to_top_left_frame() {
        let metadata = AnimationMetadata {
            width: None,
            height: None,
            frames: Some(vec![AnimationFrameSpec::Index(2)]),
            frametime: None,
            interpolate: None,
        };
        let layout = animation_layout_from_metadata(Some(&metadata), 2, 6).unwrap();

        // Vanilla SpriteContents discards AnimatedTexture when <=1 valid frame
        // remains, so isTransparent() samples the original top-left frame.
        assert_eq!(layout.frame_width, 2);
        assert_eq!(layout.frame_height, 2);
        assert_eq!(layout.unique_frames, vec![0]);
        assert_eq!(layout.initial_display_frame, 0);
    }

    #[test]
    fn explicit_empty_animation_frames_are_not_treated_as_implicit_all_frames() {
        let metadata = AnimationMetadata {
            width: None,
            height: None,
            frames: Some(Vec::new()),
            frametime: None,
            interpolate: None,
        };
        let layout = animation_layout_from_metadata(Some(&metadata), 2, 6).unwrap();

        // Optional.empty means implicit sequential frames; Optional.of([])
        // reaches SpriteContents with zero frames and therefore becomes static.
        assert_eq!(layout.unique_frames, vec![0]);
    }

    #[test]
    fn generated_sprite_uses_same_resource_pack_source_as_atlas() {
        let root = test_temp_dir("item_pack_source");
        let jar_assets = root.join("jar/assets");
        let instance = root.join("instance");
        let base_dir = jar_assets.join("minecraft/textures/item");
        let pack_dir = instance.join("resourcepacks/test_pack/assets/minecraft/textures/item");
        std::fs::create_dir_all(&base_dir).unwrap();
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::write(
            instance.join("resourcepacks/test_pack/pack.mcmeta"),
            r#"{"pack":{"pack_format":84,"description":"test"}}"#,
        )
        .unwrap();

        let mut base = image::RgbaImage::new(2, 4);
        base.put_pixel(0, 0, image::Rgba([255, 255, 255, 255]));
        let base_path = base_dir.join("cocoa_beans.png");
        base.save(&base_path).unwrap();
        std::fs::write(
            base_path.with_extension("png.mcmeta"),
            r#"{"animation":{"width":2,"height":2}}"#,
        )
        .unwrap();

        // The higher-priority pack replaces only the PNG. Vanilla must not
        // inherit animation metadata from the lower resource that it replaced.
        let pack_path = pack_dir.join("cocoa_beans.png");
        let mut replacement = image::RgbaImage::new(2, 4);
        replacement.put_pixel(1, 3, image::Rgba([255, 255, 255, 255]));
        replacement.save(&pack_path).unwrap();

        let resources = eternal_resources::test_util::test_resources(&[
            root.join("jar"),
            instance.join("resourcepacks/test_pack"),
        ]);
        let inputs = AtlasInputs::prepare(&resources).unwrap();
        let source = load_source("item/cocoa_beans", &inputs, true);
        let mask = source.alpha_mask.as_ref().unwrap();
        assert_eq!((source.w, source.h), (2, 4));
        assert!(!mask.is_opaque_in_any_frame(0, 0));
        assert!(mask.is_opaque_in_any_frame(1, 3));
        assert_eq!(source.data[alpha_index(1, 3, 2)], 255);

        std::fs::remove_dir_all(root).unwrap();
    }

    /// Eternal: a resource pack's `_n` / `_s` land where their sprite does,
    /// scaled to it; sprites without them read LabPBR's defaults; no files,
    /// no atlases.
    /// Eternal: a real build's levels drawn in bands are those it drew whole:
    /// an animation whose first frame shown isn't its first image, a cutout
    /// sprite, a still one and an unmipped item included.
    #[test]
    fn built_atlas_levels_drawn_in_bands_match_the_whole_levels() {
        let root = test_temp_dir("mip_level_zero");
        let dir = root.join("jar/assets/minecraft/textures/block");
        std::fs::create_dir_all(&dir).unwrap();
        let mut strip = image::RgbaImage::new(16, 48);
        for (i, pixel) in strip.pixels_mut().enumerate() {
            let frame = (i / (16 * 16)) as u8;
            *pixel = image::Rgba([frame * 80, (i % 251) as u8, 40, 255]);
        }
        strip.save(dir.join("magma.png")).unwrap();
        std::fs::write(
            dir.join("magma.png.mcmeta"),
            r#"{"animation":{"frames":[2,0,1],"frametime":4}}"#,
        )
        .unwrap();
        let mut cutout = image::RgbaImage::new(16, 16);
        for (i, pixel) in cutout.pixels_mut().enumerate() {
            *pixel = image::Rgba([
                30,
                200,
                (i % 7) as u8 * 30,
                if i % 3 == 0 { 0 } else { 255 },
            ]);
        }
        cutout.save(dir.join("oak_leaves.png")).unwrap();
        image::RgbaImage::from_fn(32, 32, |x, y| {
            image::Rgba([(x * 8) as u8, (y * 8) as u8, 9, 255])
        })
        .save(dir.join("stone.png"))
        .unwrap();
        let item_dir = root.join("jar/assets/minecraft/textures/item");
        std::fs::create_dir_all(&item_dir).unwrap();
        image::RgbaImage::from_fn(16, 16, |x, y| {
            image::Rgba([
                7,
                (x * 16) as u8,
                (y * 16) as u8,
                if x == y { 0 } else { 255 },
            ])
        })
        .save(item_dir.join("stick.png"))
        .unwrap();
        let resources = eternal_resources::test_util::test_resources(&[root.join("jar")]);
        let names: HashSet<&str> = [
            "minecraft:block/magma",
            "minecraft:block/oak_leaves",
            "minecraft:block/stone",
            "minecraft:item/stick",
        ]
        .into();
        let inputs = AtlasInputs::prepare(&resources).unwrap();
        let build = || TextureAtlas::build_cpu(&inputs, &names, &HashSet::new(), None);
        let mut cpu = build();
        assert!(cpu.mip_level > 0);
        assert!(
            cpu.sources.iter().any(|s| s.mip_source.is_none()
                && matches!(cpu.placements.get(s.name.as_str()), Some(Some(_)))),
            "an unmipped sprite is placed"
        );
        let size = (cpu.atlas_size, cpu.atlas_height);
        let reference = whole_levels(
            size,
            cpu.mip_level,
            &mut cpu.sources,
            &cpu.placements,
            cpu.missing,
        );
        for band_rows in [1 << cpu.mip_level, 24, cpu.atlas_height] {
            let mut banded = build();
            let levels = banded_levels(
                size,
                banded.mip_level,
                &mut banded.sources,
                &banded.placements,
                banded.missing,
                band_rows,
            );
            assert!(levels == reference, "levels differ in bands of {band_rows}");
            assert_same_animations(&banded.sources, &cpu.sources);
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn labpbr_atlases_follow_the_colour_atlas() {
        let root = test_temp_dir("labpbr_atlas");
        let dir = root.join("jar/assets/minecraft/textures/block");
        std::fs::create_dir_all(&dir).unwrap();
        let solid = |w, h, c: [u8; 4]| image::RgbaImage::from_pixel(w, h, image::Rgba(c));
        solid(16, 16, [90, 90, 90, 255])
            .save(dir.join("stone.png"))
            .unwrap();
        solid(16, 16, [200, 100, 50, 255])
            .save(dir.join("dirt.png"))
            .unwrap();
        let resources = eternal_resources::test_util::test_resources(&[root.join("jar")]);
        let names: HashSet<&str> = ["minecraft:block/stone", "minecraft:block/dirt"].into();
        let cpu = TextureAtlas::build_cpu(
            &AtlasInputs::prepare(&resources).unwrap(),
            &names,
            &HashSet::new(),
            None,
        );
        assert!(cpu.pbr_plan.is_none(), "no _n / _s files, no atlases");

        // A 32x32 normal map for a 16x16 sprite, and a specular map.
        solid(32, 32, [255, 0, 0, 200])
            .save(dir.join("stone_n.png"))
            .unwrap();
        solid(16, 16, [10, 20, 30, 40])
            .save(dir.join("stone_s.png"))
            .unwrap();
        let resources = eternal_resources::test_util::test_resources(&[root.join("jar")]);
        let cpu = TextureAtlas::build_cpu(
            &AtlasInputs::prepare(&resources).unwrap(),
            &names,
            &HashSet::new(),
            None,
        );
        // Eternal: the atlas stops at the rows sprites reach, whole mip
        // blocks, and every sprite is inside it.
        assert!(cpu.atlas_height <= cpu.atlas_size);
        assert_eq!(cpu.atlas_height % (1 << cpu.mip_level), 0);
        for source in &cpu.sources {
            if let Some(Some((_, y))) = cpu.placements.get(source.name.as_str()) {
                assert!(y + source.h <= cpu.atlas_height, "{}", source.name);
            }
        }
        let [normal, specular] = *cpu
            .pbr_plan
            .as_ref()
            .and_then(|plan| plan.draw((cpu.atlas_size, cpu.atlas_height)))
            .expect("atlases");
        let texel = |image: &[u8], name: &str, x: u32, y: u32| {
            let (cx, cy) = cpu.placements[name].unwrap();
            let i = (((cy + y) * cpu.atlas_size + cx + x) * 4) as usize;
            [image[i], image[i + 1], image[i + 2], image[i + 3]]
        };
        assert_eq!(
            texel(&normal, "minecraft:block/stone", 15, 15),
            [255, 0, 0, 200]
        );
        assert_eq!(
            texel(&specular, "minecraft:block/stone", 0, 0),
            [10, 20, 30, 40]
        );
        assert_eq!(
            texel(&normal, "minecraft:block/dirt", 3, 3),
            PBR_DEFAULTS[0]
        );
        assert_eq!(
            texel(&specular, "minecraft:block/dirt", 3, 3),
            PBR_DEFAULTS[1]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cross_namespace_texture_keys_resolve_without_minecraft_rewrite() {
        assert_eq!(
            atlas_resource_id("other:block/custom").unwrap(),
            ResourceId::new("other:textures/block/custom.png").unwrap()
        );
        assert_eq!(
            atlas_resource_id("other:item/custom").unwrap(),
            ResourceId::new("other:textures/item/custom.png").unwrap()
        );
        assert!(!uses_block_atlas_mip_chain("item/cocoa_beans"));
        assert!(!uses_block_atlas_mip_chain("particle/glitter_0"));
        assert!(uses_block_atlas_mip_chain("sculk_vein"));
        assert!(uses_block_atlas_mip_chain("other:block/custom"));
        // `atlases/blocks.json` lists three entity sprites; the chest sheet
        // is its own unmipmapped atlas.
        assert!(uses_block_atlas_mip_chain("entity/bell/bell_body"));
        assert!(uses_block_atlas_mip_chain("entity/conduit/base"));
        assert!(!uses_block_atlas_mip_chain("entity/chest/normal"));
    }
}
