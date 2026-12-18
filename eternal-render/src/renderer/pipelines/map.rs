//! Eternal: filled maps' pictures (vanilla `MapRenderer`, `MapTextureManager`
//! and the first-person map's background). Each map's 128x128 colours are a
//! texture of their own, rewritten in place when the server changes them.
//! Framed
//! maps draw in the world pass; the held map in the hand pass, through the
//! hand's projection.

use eternal_game::world::map::{DECORATION_TYPES, MAP_SIZE, MapDecoration, MapStore};
use eternal_resources::{ResourceId, ResourceManager};
use eternal_terrain::chunk::block_lighter::LightLevels;
use foldhash::{HashMap, HashMapExt};
use glam::{Mat4, Vec3};

use crate::renderer::camera::CameraUniform;
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, rhi, shader, util};

/// What a quad samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapTexture {
    /// A map's picture, by map id.
    Picture(i32),
    /// `textures/map/map_background.png`, behind a held map with no data.
    Background,
    /// `textures/map/map_background_checkerboard.png`, behind one with.
    Checkerboard,
    /// A `map_decoration_type` registry id's sprite.
    Decoration(u32),
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MapVertex {
    /// Anchor-relative in the world, hand space in the hand pass.
    pub position: [f32; 3],
    pub uv: [f32; 2],
    /// The light lane (`LightLevels::lane`).
    pub light: f32,
}

impl MapVertex {
    const BUFFER: rhi::VertexBufferLayout<'static> =
        rhi::vertex_buffer!(Self, [Float32x3, Float32x2, Float32]);
}

/// One quad, its corners in vanilla's order.
#[derive(Clone, Debug, PartialEq)]
pub struct MapQuad {
    pub texture: MapTexture,
    pub corners: [MapVertex; 4],
}

/// Eternal: a framed map to draw, `MapRenderer.submit` with `showOnlyFrame`,
/// kept as its pose rather than its quads: a wall of maps all copies of one
/// map holds a frame marker per copy, so its quads grow with the square of
/// the frames. [`MapPipeline::prepare`] makes them into the vertex buffer,
/// and leaves them there while the walls stand still.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FramedMap {
    /// Map pixels to anchor-relative world space.
    pub pose: Mat4,
    pub id: i32,
    /// The light lane (`LightLevels::lane`).
    pub light: f32,
}

impl FramedMap {
    pub fn new(pose: Mat4, id: i32, light: LightLevels) -> Self {
        Self {
            pose,
            id,
            light: light.lane(),
        }
    }
}

/// Eternal: a framed map's quad in map space, before a frame's pose.
#[derive(Clone, Debug, PartialEq)]
struct LocalQuad {
    texture: MapTexture,
    positions: [Vec3; 4],
    uvs: [[f32; 2]; 4],
}

/// `MapRenderer.submit`'s picture depth, in front of the frame's back.
const PICTURE_Z: f32 = -0.01;
/// The picture's corners in map pixels and their UVs, vanilla's order.
const PICTURE_POSITIONS: [Vec3; 4] = [
    Vec3::new(0.0, 128.0, PICTURE_Z),
    Vec3::new(128.0, 128.0, PICTURE_Z),
    Vec3::new(128.0, 0.0, PICTURE_Z),
    Vec3::new(0.0, 0.0, PICTURE_Z),
];
const PICTURE_UVS: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

/// `MapRenderer.submit`'s decoration transform after `base`: centred on its
/// spot, turned by `rot` sixteenths and scaled to an 8-pixel sprite.
// Multiplied left to right, as the pose stack does, so a held map's
// decorations come out as they always have.
fn decoration_matrix(base: Mat4, decoration: &MapDecoration) -> Mat4 {
    base * Mat4::from_translation(Vec3::new(
        f32::from(decoration.x) / 2.0 + 64.0,
        f32::from(decoration.y) / 2.0 + 64.0,
        -0.02,
    )) * Mat4::from_rotation_z((f32::from(decoration.rot) * 360.0 / 16.0).to_radians())
        * Mat4::from_scale(Vec3::new(4.0, 4.0, 3.0))
        * Mat4::from_translation(Vec3::new(-0.125, 0.125, 0.0))
}

/// `MapDecoration.renderOnFrame`: the type's `showOnItemFrame`.
fn shown_on_frame(decoration: &MapDecoration) -> bool {
    DECORATION_TYPES
        .get(decoration.kind as usize)
        .is_some_and(|(_, on_frame)| *on_frame)
}

/// Eternal: a framed map's decoration quads in map space, those
/// `renderOnFrame` keeps whose sprite is loaded (`has_sprite`). Each one
/// shown sits a thousandth in front of the last, missing sprite or not.
fn framed_decorations(
    decorations: &[MapDecoration],
    has_sprite: impl Fn(MapTexture) -> bool,
) -> Vec<LocalQuad> {
    let mut local = Vec::new();
    let at = |m: &Mat4, x: f32, y: f32, z: f32| m.transform_point3(Vec3::new(x, y, z));
    let mut index = 0;
    for decoration in decorations {
        if !shown_on_frame(decoration) {
            continue;
        }
        let texture = MapTexture::Decoration(decoration.kind);
        if has_sprite(texture) {
            let m = decoration_matrix(Mat4::IDENTITY, decoration);
            let z = index as f32 * -0.001;
            local.push(LocalQuad {
                texture,
                positions: [
                    at(&m, -1.0, 1.0, z),
                    at(&m, 1.0, 1.0, z),
                    at(&m, 1.0, -1.0, z),
                    at(&m, -1.0, -1.0, z),
                ],
                uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            });
        }
        index += 1;
    }
    local
}

/// Eternal: one quad's corners under `pose`.
#[inline]
fn put_quad(
    out: &mut [MapVertex],
    quad: usize,
    pose: &Mat4,
    positions: &[Vec3; 4],
    uvs: &[[f32; 2]; 4],
    light: f32,
) {
    let corners = &mut out[quad * 4..quad * 4 + 4];
    for (i, corner) in corners.iter_mut().enumerate() {
        *corner = MapVertex {
            position: pose.transform_point3(positions[i]).into(),
            uv: uvs[i],
            light,
        };
    }
}

/// Eternal: a stretch of vertices sharing a texture, before its bind group
/// is looked up.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TexRun {
    texture: MapTexture,
    /// In vertices.
    first: u32,
    count: u32,
}

/// Eternal: where a frame's framed maps go in the vertex buffer. Pictures
/// lead, grouped by map, then every decoration in the order submitted.
#[derive(Default)]
struct WorldPlan {
    /// Each map id's picture group: id, first quad, quads.
    pictures: Vec<(i32, u32, u32)>,
    group_of: HashMap<i32, u32>,
    /// Each framed map's picture group, `u32::MAX` for one with no quads.
    groups: Vec<u32>,
    decorations: u32,
    quads: u32,
}

impl WorldPlan {
    /// Counts `maps`' quads and lays out the picture groups.
    // Eternal: vanilla batches custom geometry by render type
    // (`SimpleFeatureRenderPhase`, keyed by `CustomFeatureRenderer.Submit`'s
    // `batchKey`), so a wall of one map is one draw of pictures and one of
    // decorations, not two draws a map. Pictures go first: their texels are
    // opaque or cut out, so their own order never shows, and every
    // decoration then blends over the pictures under it, as each does over
    // its own map's. The decorations keep their order among themselves.
    fn plan(&mut self, framed: &HashMap<i32, Vec<LocalQuad>>, maps: &[FramedMap]) {
        self.pictures.clear();
        self.group_of.clear();
        self.groups.clear();
        self.decorations = 0;
        let mut last: Option<(i32, u32)> = None;
        for map in maps {
            let Some(decorations) = framed.get(&map.id) else {
                // `sync` makes this with the picture `push_map` checks for,
                // so a map without one has nothing loaded to draw.
                self.groups.push(u32::MAX);
                continue;
            };
            let group = match last {
                Some((id, group)) if id == map.id => group,
                _ => {
                    let next = self.pictures.len() as u32;
                    let group = *self.group_of.entry(map.id).or_insert(next);
                    if group == next {
                        self.pictures.push((map.id, 0, 0));
                    }
                    last = Some((map.id, group));
                    group
                }
            };
            self.pictures[group as usize].2 += 1;
            self.groups.push(group);
            self.decorations += decorations.len() as u32;
        }
        let mut first = 0;
        for (_, group_first, count) in &mut self.pictures {
            *group_first = first;
            first += *count;
        }
        self.quads = first + self.decorations;
    }

    /// Writes `maps`' quads into `out` as [`Self::plan`] laid them out, and
    /// their runs by texture into `runs`. `out` holds at least `self.quads`
    /// quads.
    fn write(
        &self,
        framed: &HashMap<i32, Vec<LocalQuad>>,
        maps: &[FramedMap],
        out: &mut [MapVertex],
        runs: &mut Vec<TexRun>,
    ) {
        runs.clear();
        let mut picture_cursors: Vec<u32> = self.pictures.iter().map(|p| p.1).collect();
        let decoration_first = self.quads - self.decorations;
        let mut decoration = decoration_first as usize;
        let mut decoration_runs: Vec<TexRun> = Vec::new();
        for (map, &group) in maps.iter().zip(&self.groups) {
            if group == u32::MAX {
                continue;
            }
            let Some(decorations) = framed.get(&map.id) else {
                continue;
            };
            let cursor = &mut picture_cursors[group as usize];
            put_quad(
                out,
                *cursor as usize,
                &map.pose,
                &PICTURE_POSITIONS,
                &PICTURE_UVS,
                map.light,
            );
            *cursor += 1;
            for local in decorations {
                put_quad(
                    out,
                    decoration,
                    &map.pose,
                    &local.positions,
                    &local.uvs,
                    map.light,
                );
                let first = decoration as u32 * 4;
                match decoration_runs.last_mut() {
                    Some(run) if run.texture == local.texture => run.count += 4,
                    _ => decoration_runs.push(TexRun {
                        texture: local.texture,
                        first,
                        count: 4,
                    }),
                }
                decoration += 1;
            }
        }
        runs.extend(self.pictures.iter().map(|&(id, first, count)| TexRun {
            texture: MapTexture::Picture(id),
            first: first * 4,
            count: count * 4,
        }));
        runs.extend(decoration_runs);
    }
}

/// Eternal: `runs` with each texture's bind group (`set_of`), those without
/// one dropped, neighbours sharing a group joined.
fn resolve_runs<S: Copy + PartialEq>(
    runs: &[TexRun],
    mut set_of: impl FnMut(MapTexture) -> Option<S>,
    out: &mut Vec<Run<S>>,
) {
    out.clear();
    for run in runs {
        let Some(set) = set_of(run.texture) else {
            continue;
        };
        match out.last_mut() {
            Some(last) if last.set == set && last.first + last.count == run.first => {
                last.count += run.count;
            }
            _ => out.push(Run {
                set,
                first: run.first,
                count: run.count,
            }),
        }
    }
}

/// The hand pass's stand-in for the camera uniform: [`CameraUniform`]'s
/// layout, with the fog pushed out of reach.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct HandCamera {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    fog_color: [f32; 4],
    camera_block: [i32; 4],
    fog_env: [f32; 4],
    // Eternal: no dynamic lights in the hand pass.
    dynamic: crate::renderer::dynamic_lights::DynamicLights,
}

impl HandCamera {
    fn new(view_proj: Mat4) -> Self {
        const FAR: f32 = 1.0e9;
        Self {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos: [0.0, 0.0, 0.0, FAR],
            fog_color: [0.0, 0.0, 0.0, FAR],
            camera_block: [0; 4],
            fog_env: [FAR, FAR, 0.0, 0.0],
            dynamic: Default::default(),
        }
    }
}

struct Loaded {
    texture: rhi::backend::Texture,
    set: rhi::backend::BindGroup,
}

struct Picture {
    loaded: Loaded,
    version: u64,
}

/// A stretch of quads sharing a texture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run<S = rhi::backend::BindGroup> {
    set: S,
    /// In vertices.
    first: u32,
    count: u32,
}

/// Eternal: one frame in flight's vertices: its framed maps', then its held
/// maps'.
#[derive(Default)]
struct Slot {
    buffer: Option<rhi::backend::Buffer>,
    /// In vertices.
    capacity: usize,
    /// The framed maps its world vertices were made from, with the
    /// generation (`MapPipeline::generation`) they were made in; `None` once
    /// they're no longer there.
    built_from: Vec<FramedMap>,
    built_generation: Option<u64>,
    world_quads: usize,
    world_runs: Vec<Run>,
    hand_runs: Vec<Run>,
}

impl Slot {
    /// Eternal: whether the world vertices still hold `maps` as made in
    /// `generation`, so a still wall of maps isn't made again each frame.
    fn holds(&self, maps: &[FramedMap], generation: u64) -> bool {
        self.built_generation == Some(generation) && self.built_from == maps
    }
}

pub struct MapPipeline {
    pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    tex_layout: rhi::backend::BindGroupLayout,
    world_sets: Vec<rhi::backend::BindGroup>,
    world_buffers: Vec<rhi::backend::Buffer>,
    hand_sets: Vec<rhi::backend::BindGroup>,
    hand_buffers: Vec<rhi::backend::Buffer>,
    lightmap_set: rhi::backend::BindGroup,
    sampler: rhi::backend::Sampler,
    pictures: HashMap<i32, Picture>,
    /// Each map's decorations, as last synced.
    decorations: HashMap<i32, Vec<MapDecoration>>,
    sprites: HashMap<MapTexture, Loaded>,
    /// Eternal: each map's framed-map decoration quads in map space, made
    /// when its decorations or the sprites change, so a wall of framed maps
    /// only moves them under each frame's pose.
    framed: HashMap<i32, Vec<LocalQuad>>,
    /// Eternal: bumped whenever `framed`, a picture's bind group or a
    /// sprite's changes: what a slot's world vertices and runs were made
    /// from.
    generation: u64,
    slots: Vec<Slot>,
    plan: WorldPlan,
    tex_runs: Vec<TexRun>,
    // Eternal: four vertices a quad, drawn through a repeating index pattern
    // (six of them used to be written and uploaded), one buffer a frame in
    // flight, each grown only while its own frame is not in flight.
    index_buffers: Vec<Option<rhi::backend::Buffer>>,
    index_quads: Vec<usize>,
}

impl MapPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
        lightmap: &Lightmap,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let tex_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, tex_layout, lightmap.layout],
            None,
        );
        let size = std::mem::size_of::<CameraUniform>() as u64;
        let (world_sets, world_buffers) =
            util::create_uniform_sets(device, camera_layout, size, "map_world_camera");
        let (hand_sets, hand_buffers) =
            util::create_uniform_sets(device, camera_layout, size, "map_hand_camera");
        let mut pipeline = Self {
            pipeline: create_pipeline(device, targets, pipeline_layout),
            pipeline_layout,
            camera_layout,
            tex_layout,
            world_sets,
            world_buffers,
            hand_sets,
            hand_buffers,
            lightmap_set: lightmap.group,
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST),
            pictures: HashMap::new(),
            decorations: HashMap::new(),
            framed: HashMap::new(),
            sprites: HashMap::new(),
            generation: 0,
            slots: (0..MAX_FRAMES_IN_FLIGHT).map(|_| Slot::default()).collect(),
            plan: WorldPlan::default(),
            tex_runs: Vec::new(),
            index_buffers: (0..MAX_FRAMES_IN_FLIGHT).map(|_| None).collect(),
            index_quads: vec![0; MAX_FRAMES_IN_FLIGHT],
        };
        for frame in 0..MAX_FRAMES_IN_FLIGHT {
            pipeline.ensure_vertices(device, frame, 1024);
        }
        pipeline.reload_textures(device, resources);
        pipeline
    }

    /// The backgrounds and the decorations' sprites, from the resource packs.
    pub fn reload_textures(
        &mut self,
        device: &rhi::backend::Device,
        resources: &dyn ResourceManager,
    ) {
        for (_, loaded) in self.sprites.drain() {
            loaded.set.destroy(device);
            loaded.texture.destroy(device);
        }
        let mut sources = vec![
            (
                MapTexture::Background,
                "textures/map/map_background.png".to_owned(),
            ),
            (
                MapTexture::Checkerboard,
                "textures/map/map_background_checkerboard.png".to_owned(),
            ),
        ];
        sources.extend(DECORATION_TYPES.iter().enumerate().map(|(id, (name, _))| {
            (
                MapTexture::Decoration(id as u32),
                format!("textures/map/decorations/{name}.png"),
            )
        }));
        for (key, path) in sources {
            let Ok(id) = ResourceId::from_parts("minecraft", &path) else {
                continue;
            };
            let texture = super::entity_renderer::load_entity_texture(device, resources, &[id], 16);
            let set =
                util::create_texture_group(device, self.tex_layout, texture.handle(), self.sampler);
            self.sprites.insert(key, Loaded { texture, set });
        }
        self.framed.clear();
        let ids: Vec<i32> = self.decorations.keys().copied().collect();
        for id in ids {
            self.remake_framed(id);
        }
        self.generation += 1;
    }

    /// Makes a texture for each map the store holds that's new, rewrites the
    /// changed ones', and lets go of the ones it no longer holds.
    pub fn sync(
        &mut self,
        device: &rhi::backend::Device,
        maps: &MapStore,
        retired: &mut util::Retired,
        uploads: &mut util::TextureUploads,
    ) {
        let gone: Vec<i32> = self
            .pictures
            .keys()
            .copied()
            .filter(|id| maps.get(*id).is_none())
            .collect();
        for id in gone {
            if let Some(picture) = self.pictures.remove(&id) {
                retired.retire(picture.loaded.texture, picture.loaded.set);
                self.generation += 1;
            }
        }
        self.decorations.retain(|id, _| maps.get(*id).is_some());
        let framed = self.framed.len();
        self.framed.retain(|id, _| maps.get(*id).is_some());
        if self.framed.len() != framed {
            self.generation += 1;
        }
        // Eternal: every changed map's picture goes up on the next frame's
        // command buffer, into the texture it already has: a wall of maps a
        // server animates changes dozens a second, and each change used to
        // make a new texture and wait for the GPU to finish every frame
        // queued.
        for (id, data) in maps.iter() {
            if self.decorations.get(&id) != Some(&data.decorations) {
                self.decorations.insert(id, data.decorations.clone());
                self.remake_framed(id);
            } else if !self.framed.contains_key(&id) {
                self.remake_framed(id);
            }
            if self
                .pictures
                .get(&id)
                .is_some_and(|p| p.version == data.version)
            {
                continue;
            }
            let size = MAP_SIZE as u32;
            let pixels = data.rgba();
            if let Some(picture) = self.pictures.get_mut(&id) {
                // Frames still in flight finish with the old picture first:
                // the copy waits on them in queue order. The bind group
                // stays, so the vertices and runs do.
                uploads.queue_rewrite(picture.loaded.texture.handle(), pixels, size, size);
                picture.version = data.version;
                continue;
            }
            let texture =
                rhi::backend::Texture::new(device, &util::sampled_texture_desc("map", size, size));
            uploads.queue_new(texture.handle(), pixels, size, size);
            let set =
                util::create_texture_group(device, self.tex_layout, texture.handle(), self.sampler);
            self.pictures.insert(
                id,
                Picture {
                    loaded: Loaded { texture, set },
                    version: data.version,
                },
            );
            self.generation += 1;
        }
    }

    /// Whether `id`'s picture is loaded (vanilla: the level has its data).
    pub fn has_picture(&self, id: i32) -> bool {
        self.pictures.contains_key(&id)
    }

    /// `MapRenderer.submit` under `pose`, in map pixels: the picture, then
    /// its decorations (only those shown on a frame, `in_frame`). Framed maps
    /// in the world go through [`FramedMap`] instead.
    pub fn push_map(
        &self,
        quads: &mut Vec<MapQuad>,
        pose: Mat4,
        id: i32,
        in_frame: bool,
        light: LightLevels,
    ) {
        let light = light.lane();
        let vertex = |m: &Mat4, p: Vec3, uv: [f32; 2]| MapVertex {
            position: m.transform_point3(p).into(),
            uv,
            light,
        };
        quads.push(MapQuad {
            texture: MapTexture::Picture(id),
            corners: std::array::from_fn(|i| vertex(&pose, PICTURE_POSITIONS[i], PICTURE_UVS[i])),
        });
        let Some(decorations) = self.decorations.get(&id) else {
            return;
        };
        let mut index = 0;
        for decoration in decorations {
            if in_frame && !shown_on_frame(decoration) {
                continue;
            }
            let texture = MapTexture::Decoration(decoration.kind);
            if self.sprites.contains_key(&texture) {
                let m = decoration_matrix(pose, decoration);
                let z = index as f32 * -0.001;
                quads.push(MapQuad {
                    texture,
                    corners: [
                        vertex(&m, Vec3::new(-1.0, 1.0, z), [0.0, 0.0]),
                        vertex(&m, Vec3::new(1.0, 1.0, z), [1.0, 0.0]),
                        vertex(&m, Vec3::new(1.0, -1.0, z), [1.0, 1.0]),
                        vertex(&m, Vec3::new(-1.0, -1.0, z), [0.0, 1.0]),
                    ],
                });
            }
            // TODO: the decoration's name under it (`MapRenderer.submit`'s
            // `submitText`).
            index += 1;
        }
    }

    /// Eternal: `id`'s framed-map decoration quads in map space (what
    /// [`Self::prepare`] puts under each frame's pose), kept until its
    /// decorations or the sprites change.
    fn remake_framed(&mut self, id: i32) {
        let local = framed_decorations(
            self.decorations.get(&id).map_or(&[][..], Vec::as_slice),
            |texture| self.sprites.contains_key(&texture),
        );
        self.framed.insert(id, local);
        self.generation += 1;
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        self.world_buffers[frame].write(bytemuck::bytes_of(uniform));
    }

    /// Writes the framed maps' quads and the held map's, the latter seen
    /// through `hand_view_proj`, into `frame`'s vertex buffer.
    pub fn prepare(
        &mut self,
        device: &rhi::backend::Device,
        frame: usize,
        world: &[FramedMap],
        hand: &[MapQuad],
        hand_view_proj: Mat4,
    ) {
        self.hand_buffers[frame].write(bytemuck::bytes_of(&HandCamera::new(hand_view_proj)));
        // Eternal: a still wall of framed maps leaves this slot's world
        // vertices as they were the last time it was drawn; only the held
        // map's, after them, are written.
        let mut current = self.slots[frame].holds(world, self.generation);
        let mut world_quads = self.slots[frame].world_quads;
        if !current {
            self.plan.plan(&self.framed, world);
            world_quads = self.plan.quads as usize;
        }
        if self.ensure_vertices(device, frame, (world_quads + hand.len()) * 4) && current {
            // A new buffer holds nothing yet.
            current = false;
            self.plan.plan(&self.framed, world);
        }
        let slot = &mut self.slots[frame];
        let buffer = slot.buffer.as_mut().expect("made in new");
        // `MapVertex` is plain data of 4-byte alignment; mapped memory is
        // aligned far beyond that, and the buffer is `capacity` of them.
        let vertices: &mut [MapVertex] = bytemuck::cast_slice_mut(
            &mut buffer.mapped_bytes_mut()[..slot.capacity * std::mem::size_of::<MapVertex>()],
        );
        if !current {
            self.plan
                .write(&self.framed, world, vertices, &mut self.tex_runs);
            let (pictures, sprites) = (&self.pictures, &self.sprites);
            resolve_runs(
                &self.tex_runs,
                |texture| texture_set(pictures, sprites, texture),
                &mut slot.world_runs,
            );
            slot.built_from.clear();
            slot.built_from.extend_from_slice(world);
            slot.built_generation = Some(self.generation);
            slot.world_quads = world_quads;
        }
        hand_runs(
            hand,
            &mut vertices[world_quads * 4..],
            world_quads as u32 * 4,
            |texture| texture_set(&self.pictures, &self.sprites, texture),
            &mut slot.hand_runs,
        );
        self.ensure_indices(device, frame, world_quads + hand.len());
    }

    /// Eternal: `frame`'s vertex buffer holds at least `vertices`; true if it
    /// was replaced (`frame` is not in flight), its old vertices gone.
    fn ensure_vertices(
        &mut self,
        device: &rhi::backend::Device,
        frame: usize,
        vertices: usize,
    ) -> bool {
        let slot = &mut self.slots[frame];
        if slot.buffer.is_some() && vertices <= slot.capacity {
            return false;
        }
        if let Some(old) = slot.buffer.take() {
            old.destroy(device);
        }
        slot.capacity = vertices.max(1024).next_power_of_two();
        slot.buffer = Some(rhi::backend::Buffer::new(
            device,
            &format!("map_vertices_{frame}"),
            (slot.capacity * std::mem::size_of::<MapVertex>()) as u64,
            rhi::BufferUsages::VERTEX,
            rhi::MemoryLocation::Host,
        ));
        slot.built_generation = None;
        true
    }

    /// Eternal: `frame`'s index buffer holds the pattern for `quads` quads.
    fn ensure_indices(&mut self, device: &rhi::backend::Device, frame: usize, quads: usize) {
        if quads <= self.index_quads[frame] {
            return;
        }
        let capacity = quads.next_power_of_two().max(256);
        if let Some(old) = self.index_buffers[frame].take() {
            old.destroy(device);
        }
        let indices: Vec<u32> = (0..capacity as u32)
            .flat_map(|quad| [0, 1, 2, 0, 2, 3].map(|corner| quad * 4 + corner))
            .collect();
        self.index_buffers[frame] = Some(rhi::backend::Buffer::with_data(
            device,
            "map_indices",
            bytemuck::cast_slice(&indices),
            rhi::BufferUsages::INDEX,
        ));
        self.index_quads[frame] = capacity;
    }

    pub fn draw_world(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        let runs = &self.slots[frame].world_runs;
        self.draw(pass, frame, runs, self.world_sets[frame]);
    }

    pub fn draw_hand(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        let runs = &self.slots[frame].hand_runs;
        self.draw(pass, frame, runs, self.hand_sets[frame]);
    }

    fn draw(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        runs: &[Run],
        camera: rhi::backend::BindGroup,
    ) {
        let Some(vertices) = &self.slots[frame].buffer else {
            return;
        };
        if runs.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, camera);
        pass.set_bind_group(2, self.lightmap_set);
        pass.set_vertex_buffer(0, vertices.handle());
        if let Some(indices) = &self.index_buffers[frame] {
            pass.set_index_buffer(indices.handle());
        }
        for run in runs {
            pass.set_bind_group(1, run.set);
            // Runs are whole quads: 4 vertices, 6 indices each.
            pass.draw_indexed(run.count / 4 * 6, 1, run.first / 4 * 6, 0, 0);
        }
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        std::mem::replace(
            &mut self.pipeline,
            create_pipeline(device, targets, self.pipeline_layout),
        )
        .destroy(device);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        for loaded in self
            .sprites
            .drain()
            .map(|(_, loaded)| loaded)
            .chain(self.pictures.drain().map(|(_, picture)| picture.loaded))
        {
            loaded.set.destroy(device);
            loaded.texture.destroy(device);
        }
        util::destroy_buffers(device, &mut self.world_buffers);
        util::destroy_buffers(device, &mut self.hand_buffers);
        util::destroy_bind_groups(device, self.world_sets.drain(..));
        util::destroy_bind_groups(device, self.hand_sets.drain(..));
        for slot in &mut self.slots {
            if let Some(buffer) = slot.buffer.take() {
                buffer.destroy(device);
            }
            slot.built_generation = None;
        }
        for buffer in self.index_buffers.iter_mut().filter_map(Option::take) {
            buffer.destroy(device);
        }
        self.sampler.destroy(device);
        std::mem::take(&mut self.pipeline).destroy(device);
        self.pipeline_layout.destroy(device);
        self.camera_layout.destroy(device);
        self.tex_layout.destroy(device);
    }
}

/// The bind group `texture` samples, if loaded.
fn texture_set(
    pictures: &HashMap<i32, Picture>,
    sprites: &HashMap<MapTexture, Loaded>,
    texture: MapTexture,
) -> Option<rhi::backend::BindGroup> {
    match texture {
        MapTexture::Picture(id) => pictures.get(&id).map(|p| p.loaded.set),
        texture => sprites.get(&texture).map(|loaded| loaded.set),
    }
}

/// `quads`' vertices into `out` (vertex `base` of the buffer on), in runs by
/// texture (`set_of`). Quads keep their order: the background goes under the
/// picture, the picture under its decorations. Quads with no texture loaded
/// are left out.
fn hand_runs<S: Copy + PartialEq>(
    quads: &[MapQuad],
    out: &mut [MapVertex],
    base: u32,
    mut set_of: impl FnMut(MapTexture) -> Option<S>,
    runs: &mut Vec<Run<S>>,
) {
    runs.clear();
    // Eternal: a held map repeats one texture for its background's quads.
    let mut last: Option<(MapTexture, Option<S>)> = None;
    let mut written = 0;
    for quad in quads {
        let set = match last {
            Some((texture, set)) if texture == quad.texture => set,
            _ => {
                let set = set_of(quad.texture);
                last = Some((quad.texture, set));
                set
            }
        };
        let Some(set) = set else {
            continue;
        };
        out[written..written + 4].copy_from_slice(&quad.corners);
        let first = base + written as u32;
        written += 4;
        match runs.last_mut() {
            Some(run) if run.set == set && run.first + run.count == first => run.count += 4,
            _ => runs.push(Run {
                set,
                first,
                count: 4,
            }),
        }
    }
}

/// `RenderTypes.text`: both sides, depth tested and written.
fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            depth: Some(rhi::DepthState::WRITE),
            blend: Some(rhi::BlendState::TRANSLUCENT),
            cull_mode: rhi::CullMode::None,
            ..rhi::RenderPipelineDesc::new(
                "map",
                shader::include_shader!("map.vert"),
                shader::include_shader!("map.frag"),
                &[MapVertex::BUFFER],
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use bytemuck::Zeroable;

    use super::*;

    fn decoration(kind: u32, x: i8) -> MapDecoration {
        MapDecoration {
            kind,
            x,
            y: 0,
            rot: 0,
            name: None,
        }
    }

    fn framed_of(entries: &[(i32, &[MapDecoration])]) -> HashMap<i32, Vec<LocalQuad>> {
        entries
            .iter()
            .map(|(id, decorations)| (*id, framed_decorations(decorations, |_| true)))
            .collect()
    }

    fn at(x: f32, id: i32) -> FramedMap {
        FramedMap {
            pose: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
            id,
            light: 7.0,
        }
    }

    #[test]
    fn framed_maps_keep_only_decorations_shown_on_a_frame() {
        // Player (0) is hidden on a frame; frame (1) and target_x (4) show.
        let quads = framed_decorations(
            &[decoration(0, 0), decoration(1, 10), decoration(4, 20)],
            |_| true,
        );
        let textures: Vec<_> = quads.iter().map(|q| q.texture).collect();
        assert_eq!(
            textures,
            [MapTexture::Decoration(1), MapTexture::Decoration(4)]
        );
        // The hidden one takes no depth step; a missing sprite does.
        assert_eq!(quads[0].positions[0].z, -0.02);
        let missing = framed_decorations(&[decoration(1, 10), decoration(4, 20)], |t| {
            t != MapTexture::Decoration(1)
        });
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0], quads[1]);
    }

    #[test]
    fn framed_quads_match_the_uncached_path() {
        let decorations = [decoration(1, 30), decoration(26, -50)];
        let framed = framed_of(&[(3, &decorations)]);
        let map = FramedMap {
            pose: Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0))
                * Mat4::from_rotation_y(0.7)
                * Mat4::from_scale(Vec3::splat(0.0078125)),
            id: 3,
            light: 5.0,
        };
        let mut plan = WorldPlan::default();
        plan.plan(&framed, &[map]);
        assert_eq!(plan.quads, 3);
        let mut out = vec![MapVertex::zeroed(); 12];
        let mut runs = Vec::new();
        plan.write(&framed, &[map], &mut out, &mut runs);
        // The quads `push_map` made on the spot, the same pose, the same order.
        let mut picture = vec![MapVertex::zeroed(); 4];
        put_quad(
            &mut picture,
            0,
            &map.pose,
            &PICTURE_POSITIONS,
            &PICTURE_UVS,
            5.0,
        );
        assert_eq!(out[..4], picture[..]);
        let m = decoration_matrix(Mat4::IDENTITY, &decorations[1]);
        let corner = map
            .pose
            .transform_point3(m.transform_point3(Vec3::new(-1.0, 1.0, -0.001)));
        assert_eq!(out[8].position, <[f32; 3]>::from(corner));
        assert_eq!(out[8].uv, [0.0, 0.0]);
        assert_eq!(out[8].light, 5.0);
    }

    #[test]
    fn a_wall_of_one_map_is_one_run_of_pictures_and_one_of_markers() {
        let frame = [decoration(1, 0), decoration(1, 8)];
        let framed = framed_of(&[(0, &frame)]);
        let maps: Vec<_> = (0..16).map(|i| at(i as f32, 0)).collect();
        let mut plan = WorldPlan::default();
        plan.plan(&framed, &maps);
        assert_eq!(plan.quads, 16 * 3);
        let mut out = vec![MapVertex::zeroed(); 16 * 3 * 4];
        let mut runs = Vec::new();
        plan.write(&framed, &maps, &mut out, &mut runs);
        assert_eq!(
            runs,
            [
                TexRun {
                    texture: MapTexture::Picture(0),
                    first: 0,
                    count: 16 * 4,
                },
                TexRun {
                    texture: MapTexture::Decoration(1),
                    first: 16 * 4,
                    count: 32 * 4,
                },
            ]
        );
        // The pictures in submission order, each map's markers after the
        // last map's.
        assert_eq!(out[4].position[0] - out[0].position[0], 1.0);
        assert_eq!(out[16 * 4 + 8].position[0] - out[16 * 4].position[0], 1.0);
    }

    #[test]
    fn pictures_group_by_map_and_markers_keep_their_order() {
        let framed = framed_of(&[
            (7, &[decoration(1, 0), decoration(4, 0)]),
            (9, &[decoration(4, 0)]),
        ]);
        let maps = [at(0.0, 7), at(1.0, 9), at(2.0, 7), at(3.0, 5)];
        let mut plan = WorldPlan::default();
        plan.plan(&framed, &maps);
        // Map 5 isn't synced: left out.
        assert_eq!(plan.quads, 3 + 5);
        let mut out = vec![MapVertex::zeroed(); 8 * 4];
        let mut runs = Vec::new();
        plan.write(&framed, &maps, &mut out, &mut runs);
        let run = |texture, first: u32, count: u32| TexRun {
            texture,
            first: first * 4,
            count: count * 4,
        };
        assert_eq!(
            runs,
            [
                run(MapTexture::Picture(7), 0, 2),
                run(MapTexture::Picture(9), 2, 1),
                run(MapTexture::Decoration(1), 3, 1),
                run(MapTexture::Decoration(4), 4, 2),
                run(MapTexture::Decoration(1), 6, 1),
                run(MapTexture::Decoration(4), 7, 1),
            ]
        );
        // Map 7's second picture is the one 2 to the right.
        assert_eq!(out[4].position[0] - out[0].position[0], 2.0);
    }

    #[test]
    fn runs_drop_unloaded_textures_and_join_shared_sets() {
        let runs = [
            TexRun {
                texture: MapTexture::Picture(1),
                first: 0,
                count: 4,
            },
            TexRun {
                texture: MapTexture::Picture(2),
                first: 4,
                count: 8,
            },
            TexRun {
                texture: MapTexture::Decoration(1),
                first: 12,
                count: 4,
            },
            TexRun {
                texture: MapTexture::Decoration(4),
                first: 16,
                count: 4,
            },
        ];
        let mut out = Vec::new();
        resolve_runs(
            &runs,
            |texture| match texture {
                MapTexture::Picture(2) => None,
                MapTexture::Decoration(_) => Some(9u32),
                _ => Some(1),
            },
            &mut out,
        );
        assert_eq!(
            out,
            [
                Run {
                    set: 1,
                    first: 0,
                    count: 4
                },
                Run {
                    set: 9,
                    first: 12,
                    count: 8
                },
            ]
        );
    }

    #[test]
    fn hand_runs_follow_the_world_and_skip_unloaded_quads() {
        let quad = |texture, x: f32| MapQuad {
            texture,
            corners: [MapVertex {
                position: [x, 0.0, 0.0],
                uv: [0.0; 2],
                light: 0.0,
            }; 4],
        };
        let quads = [
            quad(MapTexture::Checkerboard, 0.0),
            quad(MapTexture::Checkerboard, 1.0),
            quad(MapTexture::Picture(3), 2.0),
            quad(MapTexture::Decoration(1), 3.0),
        ];
        let mut out = vec![MapVertex::zeroed(); 16];
        let mut runs = Vec::new();
        hand_runs(
            &quads,
            &mut out,
            100,
            |texture| match texture {
                MapTexture::Picture(_) => None,
                MapTexture::Checkerboard => Some(1u32),
                _ => Some(2),
            },
            &mut runs,
        );
        assert_eq!(
            runs,
            [
                Run {
                    set: 1,
                    first: 100,
                    count: 8
                },
                Run {
                    set: 2,
                    first: 108,
                    count: 4
                },
            ]
        );
        assert_eq!(out[8].position[0], 3.0);
    }

    #[test]
    fn a_slot_holds_only_the_maps_and_generation_it_was_made_from() {
        let maps = [at(0.0, 1), at(1.0, 1)];
        let mut slot = Slot::default();
        assert!(!slot.holds(&maps, 0));
        slot.built_from.extend_from_slice(&maps);
        slot.built_generation = Some(4);
        assert!(slot.holds(&maps, 4));
        // A sprite reload or new decorations bump the generation.
        assert!(!slot.holds(&maps, 5));
        // A frame moved, gone or lit differently.
        assert!(!slot.holds(&maps[..1], 4));
        let mut moved = maps;
        moved[1].light = 8.0;
        assert!(!slot.holds(&moved, 4));
    }

    #[test]
    fn the_hand_camera_matches_the_world_cameras_layout() {
        assert_eq!(
            std::mem::size_of::<HandCamera>(),
            std::mem::size_of::<CameraUniform>()
        );
    }
}
