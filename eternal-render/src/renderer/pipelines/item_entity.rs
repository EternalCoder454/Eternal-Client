// Eternal: resolved draws kept between frames.
pub mod draw_memo;

// Eternal: foldhash, not SipHash; these maps are looked up per entity per
// frame.
use std::sync::Arc;

use eternal_game::world::block::model::{
    BakedModel, BakedQuad, Direction, TextureId, direction_from_positions,
};
use eternal_models::entity_model::pack_normal;
use eternal_terrain::chunk::atlas::{AtlasRegion, AtlasUVMap, SpriteAlphaMask, TextureAtlas};
use eternal_terrain::chunk::block_lighter::LightLevels;
use foldhash::{HashMap, HashMapExt};
use glam::{Mat3, Mat4};

use crate::renderer::camera::CameraUniform;
use crate::renderer::pipelines::core_item;
use crate::renderer::pipelines::entity_renderer::NO_OVERLAY;
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::stream_store::LineWriter;
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, rhi, shader, util};

/// Item-only vertex format. Vanilla's ENTITY item format keeps UV0 as floats
/// and carries a baked face normal; both matter here because generated sprite
/// texel boundaries must line up with extrusion geometry and dropped items use
/// the normal for two-direction diffuse lighting.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct ItemVertex {
    position: [f32; 3],
    tex_coords: [f32; 2],
    light_tint: u32,
    normal: [i8; 4],
    tint_index: u32,
}

impl ItemVertex {
    const BUFFER: rhi::VertexBufferLayout<'static> =
        rhi::vertex_buffer!(Self, [Float32x3, Float32x2, Unorm8x4, Snorm8x4, Uint32]);
}

#[derive(Clone)]
pub struct ItemRenderInfo {
    pub item_name: Arc<str>,
    /// `0xRRGGBB` while the item entity glows.
    pub outline_color: Option<u32>,
    /// Evaluated tint palette, shared by every copy of one dropped stack.
    pub tints: Arc<[u32]>,
    pub model_matrix: Mat4,
    pub light: LightLevels,
    /// `OverlayTexture`'s colour, for a block an entity draws flashing.
    pub overlay: [f32; 4],
    /// Eternal: `ItemStack.hasFoil`, drawn again with the glint.
    pub glint: bool,
}

/// A block state's model as an entity draws it (`BlockModelRenderState`):
/// its item mesh, centred as an item's is, and the light its block emits.
#[derive(Clone)]
pub struct BlockModel {
    pub mesh: Arc<str>,
    /// `blockLightCoords`.
    pub emitted: LightLevels,
    /// `tintLayers`.
    pub tints: Arc<[u32]>,
    /// A built-in model's `transformation`, in block space.
    pub transform: Mat4,
}

impl BlockModel {
    /// `BlockModelRenderState.submit` with `pose` at the block's corner, lit
    /// by `light` raised to the block's own.
    pub fn submit(
        &self,
        pose: Mat4,
        light: LightLevels,
        overlay: [f32; 4],
        outline_color: Option<u32>,
    ) -> ItemRenderInfo {
        ItemRenderInfo {
            item_name: self.mesh.clone(),
            outline_color,
            tints: self.tints.clone(),
            model_matrix: pose * self.transform * Mat4::from_translation(glam::Vec3::splat(0.5)),
            light: light.max(self.emitted),
            overlay,
            glint: false,
        }
    }
}

/// What the item-entity renderer needs to place a mesh: whether it baked from a
/// 3D (block) model, plus its local-space bounding box used for the hover
/// height and the 3D-vs-flat copy layout (vanilla reads these off
/// `getModelBoundingBox`).
#[derive(Clone, Copy)]
pub struct ItemMeshInfo {
    pub is_block_model: bool,
    pub bounds_min: glam::Vec3,
    pub bounds_max: glam::Vec3,
}

struct MeshEntry {
    buffer: rhi::backend::Buffer,
    vertex_count: u32,
    is_3d_model: bool,
    /// Vanilla `BakedQuad.MaterialInfo`: a sprite with partial alpha draws on
    /// the translucent item sheet, everything else on the cutout one.
    translucent: bool,
    bounds_min: glam::Vec3,
    bounds_max: glam::Vec3,
    /// Eternal: the [`ItemEntityPipeline::clock`] it was last looked up at.
    last_used: std::cell::Cell<u64>,
    /// Eternal: `(first, count, tint index)` runs of its vertices, for a
    /// shader pack's item program, which takes one tint a draw.
    tint_runs: Box<[(u32, u32, u32)]>,
}

/// Eternal: `vertices` split into runs of one tint index.
fn tint_runs(vertices: &[ItemVertex]) -> Box<[(u32, u32, u32)]> {
    let mut runs: Vec<(u32, u32, u32)> = Vec::new();
    for (i, v) in vertices.iter().enumerate() {
        match runs.last_mut() {
            Some((_, count, tint)) if *tint == v.tint_index => *count += 1,
            _ => runs.push((i as u32, 1, v.tint_index)),
        }
    }
    runs.into_boxed_slice()
}

/// Eternal: `0xAARRGGBB` as the tint a pack's push block takes.
fn argb_tint(color: u32) -> [f32; 4] {
    let [b, g, r, a] = color.to_le_bytes();
    [r, g, b, a].map(|c| f32::from(c) / 255.0)
}

/// Eternal: how many meshes of on-demand item combinations
/// (`<definition>#c<parts>`) stay built before the least recently drawn are
/// freed, down to three quarters of it. A server's vehicles can have tens of
/// thousands of combinations; without a bound each new one stays for good.
const COMBINATION_MESHES_KEPT: usize = 256;

fn is_combination(name: &str) -> bool {
    name.contains("#c")
}

/// The per-frame tint palette, `ItemPipelineShared::tints`.
const ITEM_TINTS: &[rhi::BindGroupLayoutEntry] = &[rhi::BindGroupLayoutEntry::storage(
    rhi::ShaderStages::VERTEX,
)];

/// The item pipelines' bind groups: camera, atlas, tint palette.
const ITEM_BIND_GROUPS: [&[rhi::BindGroupLayoutEntry]; 3] =
    [util::VERTEX_UNIFORM, util::FRAGMENT_TEXTURE, ITEM_TINTS];

/// One drawn copy of an item mesh, read per instance (binding 1) by
/// item_instance.glsl.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct ItemInstance {
    model: [f32; 16],
    /// The inverse transpose of the model's 3x3, for the baked normals.
    normal_matrix: [f32; 9],
    /// The light lane (`LightLevels::lane`).
    light: f32,
    /// The copy's slice of the tint palette: base, count.
    tints: [u32; 2],
    /// The glowing outline's `0xRRGGBB`, read only by the outline pass.
    outline_color: u32,
    overlay: [f32; 4],
}

/// What a copy adds over its mesh beyond light and tints: the glowing
/// outline's `0xRRGGBB`, 0 for none, and its overlay colour.
#[derive(Clone, Copy)]
pub struct ItemMarks {
    pub outline_color: u32,
    pub overlay: [f32; 4],
}

impl Default for ItemMarks {
    fn default() -> Self {
        Self {
            outline_color: 0,
            overlay: NO_OVERLAY,
        }
    }
}

impl ItemInstance {
    const BUFFER: rhi::VertexBufferLayout<'static> = rhi::VertexBufferLayout {
        stride: size_of::<Self>() as u32,
        step_mode: rhi::VertexStepMode::Instance,
        attributes: &rhi::packed_attributes(
            5,
            [
                rhi::VertexFormat::Float32x4,
                rhi::VertexFormat::Float32x4,
                rhi::VertexFormat::Float32x4,
                rhi::VertexFormat::Float32x4,
                rhi::VertexFormat::Float32x3,
                rhi::VertexFormat::Float32x3,
                rhi::VertexFormat::Float32x3,
                rhi::VertexFormat::Float32,
                rhi::VertexFormat::Uint32x2,
                rhi::VertexFormat::Uint32,
                rhi::VertexFormat::Float32x4,
            ],
        ),
    };

    /// `normal_basis` carries the model's normals on into world space.
    fn new(
        model: &Mat4,
        normal_basis: Mat3,
        light: f32,
        tints: [u32; 2],
        marks: ItemMarks,
    ) -> Self {
        Self {
            model: model.to_cols_array(),
            normal_matrix: (normal_basis * Mat3::from_mat4(*model).inverse().transpose())
                .to_cols_array(),
            light,
            tints,
            outline_color: marks.outline_color,
            overlay: marks.overlay,
        }
    }
}

/// One instanced draw: `count` copies of a mesh from instance `first`.
#[derive(Clone, Copy)]
struct Run {
    buffer: rhi::backend::BufferHandle,
    vertex_count: u32,
    first: u32,
    count: u32,
    /// Eternal: the skin a player head samples in place of the atlas.
    skin: Option<rhi::backend::BindGroup>,
}

/// Eternal: an item named this, then a head key, is the player head mesh
/// drawn with the skin [`ItemEntityPipeline::sync_head_skins`] holds for the
/// key: a head worn, held or dropped in the world shows its owner's skin.
pub const HEAD_SKIN_ITEM_PREFIX: &str = "player_head#skin:";

/// The mesh an item draws, and the head skin it samples, if it draws.
fn item_mesh<'a>(
    item: &ItemRenderInfo,
    meshes: &'a HashMap<String, MeshEntry>,
    skins: &HashMap<String, HeadSkin>,
) -> Option<(&'a MeshEntry, Option<rhi::backend::BindGroup>)> {
    match item.item_name.strip_prefix(HEAD_SKIN_ITEM_PREFIX) {
        Some(key) => {
            let skin = skins.get(key)?;
            Some((
                meshes.get(super::gui_item::PLAYER_HEAD_SKIN_MESH)?,
                Some(skin.group),
            ))
        }
        None => Some((meshes.get(&*item.item_name)?, None)),
    }
}

/// Eternal: what [`item_mesh`] found for an item, copied out of the mesh so
/// a frame's passes read it from a list rather than hashing the name again.
#[derive(Clone, Copy)]
struct ResolvedMesh {
    /// The mesh's identity, its address in the map.
    mesh: usize,
    buffer: rhi::backend::BufferHandle,
    vertex_count: u32,
    translucent: bool,
    skin: Option<rhi::backend::BindGroup>,
}

/// Eternal: [`item_mesh`] for each of `items`, into `out` by item index.
/// The lookups go by the name's `Arc` address in `by_name`, emptied first:
/// the copies of a stack, a wall of frames and a crowd holding one item
/// share a name, and an address hashes for less than the string it points
/// to. While `items` lives no two names can share an address.
fn resolve_meshes(
    items: &[ItemRenderInfo],
    meshes: &HashMap<String, MeshEntry>,
    skins: &HashMap<String, HeadSkin>,
    by_name: &mut HashMap<usize, Option<ResolvedMesh>>,
    out: &mut Vec<Option<ResolvedMesh>>,
) {
    by_name.clear();
    out.clear();
    out.extend(items.iter().map(|item| {
        let address = Arc::as_ptr(&item.item_name).cast::<u8>() as usize;
        *by_name.entry(address).or_insert_with(|| {
            item_mesh(item, meshes, skins).map(|(mesh, skin)| ResolvedMesh {
                mesh: std::ptr::from_ref(mesh) as usize,
                buffer: mesh.buffer.handle(),
                vertex_count: mesh.vertex_count,
                translucent: mesh.translucent,
                skin,
            })
        })
    }));
}

/// Eternal: whether a shader pack's item program draws `item`: a mesh on the
/// cutout sheet with the atlas (a head's skin is a texture of its own).
fn pack_draws(item: &ItemRenderInfo, translucent: bool) -> bool {
    !translucent && !item.item_name.starts_with(HEAD_SKIN_ITEM_PREFIX)
}

/// What [`order_by_mesh`] groups an item's copy by.
#[derive(Clone, Copy)]
struct MeshKey {
    /// The mesh's identity.
    mesh: usize,
    translucent: bool,
    /// Drawn with a head's own skin.
    skinned: bool,
}

/// [`order_by_mesh`]'s sort key: sheet, mesh, a skinned head's own slot,
/// then the item's index, which makes every key unique.
type SortKey = (u8, usize, u32, u32);

/// The cut-out copies first, grouped by mesh so each mesh is one instanced
/// draw however its copies were interleaved (a wall of frames alternates
/// frame and item), in their given order within a mesh: depth testing makes
/// their order otherwise invisible. A skinned head stays apart, its skin
/// bound for it alone. The translucent copies after, in the order given, as
/// they blend; those that draw nothing last.
///
/// Eternal: `order` comes in as the last frame's order and `keyed` as any
/// list, kept only for its allocation. Most frames draw the same copies as
/// the last, and as the keys are unique, an order along which they rise is
/// the sort's one answer: checked in a pass, it spares the sort.
fn order_by_mesh(
    meshes: impl Iterator<Item = Option<MeshKey>>,
    keyed: &mut Vec<SortKey>,
    order: &mut Vec<u32>,
) {
    keyed.clear();
    keyed.extend((0..).zip(meshes).map(|(index, key)| match key {
        Some(key) if !key.translucent => {
            (0, key.mesh, if key.skinned { index + 1 } else { 0 }, index)
        }
        Some(_) => (1, 0, 0, index),
        None => (2, 0, 0, index),
    }));
    if rises_along(keyed, order) {
        return;
    }
    keyed.sort_unstable();
    order.clear();
    order.extend(keyed.iter().map(|&(.., index)| index));
}

/// Eternal: whether `order` holds every index of `keyed` once and their keys
/// strictly rise along it. Strictly rising, `order.len()` indices that are
/// all in range are all different, so `order` is a permutation.
fn rises_along(keyed: &[SortKey], order: &[u32]) -> bool {
    if order.len() != keyed.len() {
        return false;
    }
    let mut last: Option<&SortKey> = None;
    for &index in order {
        let Some(key) = keyed.get(index as usize) else {
            return false;
        };
        if last.is_some_and(|last| last >= key) {
            return false;
        }
        last = Some(key);
    }
    true
}

/// Groups the `items` that `keep` picks into runs of adjacent copies sharing
/// a mesh; instance `i` is item `order[i]`, whose mesh is
/// `resolved[order[i]]`.
fn runs(
    items: &[ItemRenderInfo],
    order: &[u32],
    resolved: &[Option<ResolvedMesh>],
    keep: impl Fn(&ItemRenderInfo, &ResolvedMesh) -> bool,
) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    // Eternal: the mesh of `runs.last()`.
    let mut last_mesh = 0;
    for (index, &item) in (0..).zip(order) {
        let Some(mesh) = &resolved[item as usize] else {
            continue;
        };
        if !keep(&items[item as usize], mesh) {
            continue;
        }
        match runs.last_mut() {
            Some(last)
                if last_mesh == mesh.mesh
                    && last.skin == mesh.skin
                    && last.first + last.count == index =>
            {
                last.count += 1;
            }
            _ => {
                last_mesh = mesh.mesh;
                runs.push(Run {
                    buffer: mesh.buffer,
                    vertex_count: mesh.vertex_count,
                    first: index,
                    count: 1,
                    skin: mesh.skin,
                });
            }
        }
    }
    runs
}

/// Eternal: a skin uploaded for the player heads drawn in the world.
struct HeadSkin {
    texture: rhi::backend::Texture,
    group: rhi::backend::BindGroup,
}

/// A host buffer per frame in flight, filled from the start each frame. It
/// only grows in `begin_frame`, before any draw reading it is recorded.
pub struct FrameArena<T> {
    buffers: Vec<Option<rhi::backend::Buffer>>,
    capacities: Vec<usize>,
    cursors: Vec<usize>,
    usage: rhi::BufferUsages,
    label: String,
    /// Eternal: where the buffers live; see [`Self::streamed`].
    location: rhi::MemoryLocation,
    _element: std::marker::PhantomData<T>,
}

impl<T: bytemuck::Pod> FrameArena<T> {
    pub fn new(device: &rhi::backend::Device, usage: rhi::BufferUsages, label: String) -> Self {
        let mut arena = Self {
            buffers: (0..MAX_FRAMES_IN_FLIGHT).map(|_| None).collect(),
            capacities: vec![0; MAX_FRAMES_IN_FLIGHT],
            cursors: vec![0; MAX_FRAMES_IN_FLIGHT],
            usage,
            label,
            location: rhi::MemoryLocation::Host,
            _element: std::marker::PhantomData,
        };
        for frame in 0..MAX_FRAMES_IN_FLIGHT {
            arena.begin_frame(device, frame, 1);
        }
        arena
    }

    /// Eternal: [`Self::new`] in cached system memory written with
    /// non-temporal stores, as entity instances are
    /// ([`entity_renderer::stream_location`]): a busy hub's dropped and held
    /// items wrote their 132-byte instances one `memcpy` at a time into
    /// write-combined video memory, 2.4% of its frame.
    ///
    /// [`entity_renderer::stream_location`]: super::entity_renderer::stream_location
    pub fn streamed(
        device: &rhi::backend::Device,
        usage: rhi::BufferUsages,
        label: String,
    ) -> Self {
        let mut arena = Self::new(device, usage, label);
        arena.location = super::entity_renderer::stream_location();
        for frame in 0..MAX_FRAMES_IN_FLIGHT {
            arena.capacities[frame] = 0;
            arena.begin_frame(device, frame, 1);
        }
        arena
    }

    /// Whether the buffers take non-temporal stores.
    fn streams(&self) -> bool {
        matches!(self.location, rhi::MemoryLocation::HostStream)
    }

    /// Restarts `frame`'s buffer, growing it to hold `required` elements;
    /// true if it was replaced.
    pub fn begin_frame(
        &mut self,
        device: &rhi::backend::Device,
        frame: usize,
        required: usize,
    ) -> bool {
        self.cursors[frame] = 0;
        if self.capacities[frame] >= required.max(1) {
            return false;
        }
        if let Some(buffer) = self.buffers[frame].take() {
            buffer.destroy(device);
        }
        self.capacities[frame] = required.max(1).next_power_of_two();
        self.buffers[frame] = Some(rhi::backend::Buffer::new(
            device,
            &format!("{}_{frame}", self.label),
            self.byte_capacity(frame),
            self.usage,
            self.location,
        ));
        true
    }

    /// Appends `elements`, returning the index of the first.
    pub fn push(&mut self, frame: usize, elements: &[T]) -> u32 {
        let base = self.cursors[frame];
        let end = base + elements.len();
        debug_assert!(end <= self.capacities[frame]);
        self.buffers[frame]
            .as_mut()
            .expect("allocated in new")
            .write_at(base * size_of::<T>(), bytemuck::cast_slice(elements));
        self.cursors[frame] = end;
        base as u32
    }

    /// Eternal: [`Self::push`] of `count` elements written in place: the
    /// bytes of their slots and the index of the first. One claim for a
    /// frame's copies spares a write, and its checks, per copy.
    pub fn claim(&mut self, frame: usize, count: usize) -> (u32, &mut [u8]) {
        let base = self.cursors[frame];
        let end = base + count;
        debug_assert!(end <= self.capacities[frame]);
        self.cursors[frame] = end;
        let bytes = self.buffers[frame]
            .as_mut()
            .expect("allocated in new")
            .mapped_bytes_mut();
        (
            base as u32,
            &mut bytes[base * size_of::<T>()..end * size_of::<T>()],
        )
    }

    pub fn buffer(&self, frame: usize) -> &rhi::backend::Buffer {
        self.buffers[frame].as_ref().expect("allocated in new")
    }

    fn byte_capacity(&self, frame: usize) -> u64 {
        (self.capacities[frame] * size_of::<T>()) as u64
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        for buffer in self.buffers.iter_mut().filter_map(Option::take) {
            buffer.destroy(device);
        }
    }
}

/// Bind group layouts, per-frame camera UBOs, the atlas group, and the tint
/// palette and instance buffers shared by pipelines that draw item meshes
/// with the item shaders.
pub struct ItemPipelineShared {
    pub pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    atlas_layout: rhi::backend::BindGroupLayout,
    tint_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    /// The shared [`Lightmap`]'s group, set 3.
    lightmap_set: rhi::backend::BindGroup,
    atlas_set: rhi::backend::BindGroup,
    atlas_sampler: rhi::backend::Sampler,
    camera_buffers: Vec<rhi::backend::Buffer>,
    tints: FrameArena<u32>,
    /// Each frame's tint palette group, re-pointed when `tints` grows.
    tint_sets: Vec<rhi::backend::BindGroup>,
    instances: FrameArena<ItemInstance>,
}

impl ItemPipelineShared {
    pub fn new(
        device: &rhi::backend::Device,
        atlas: &TextureAtlas,
        lightmap: &Lightmap,
        label: &str,
    ) -> Self {
        let [camera_layout, atlas_layout, tint_layout] =
            ITEM_BIND_GROUPS.map(|entries| rhi::backend::create_bind_group_layout(device, entries));

        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, atlas_layout, tint_layout, lightmap.layout],
            None,
        );

        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            size_of::<CameraUniform>() as u64,
            &format!("{label}_camera"),
        );
        // Vanilla's items atlas has no mip chain, so generated items sample
        // level 0. TODO: block-model items draw from the mipmapped blocks atlas
        // in vanilla; pomme samples those at level 0 too.
        let atlas_sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);

        let tints = FrameArena::new(device, rhi::BufferUsages::STORAGE, format!("{label}_tints"));
        let instances = FrameArena::streamed(
            device,
            rhi::BufferUsages::VERTEX,
            format!("{label}_instances"),
        );
        let mut this = Self {
            pipeline_layout,
            camera_layout,
            atlas_layout,
            tint_layout,
            camera_sets,
            lightmap_set: lightmap.group,
            atlas_set: rhi::backend::BindGroup::default(),
            atlas_sampler,
            camera_buffers,
            tints,
            tint_sets: vec![rhi::backend::BindGroup::default(); MAX_FRAMES_IN_FLIGHT],
            instances,
        };
        for frame in 0..MAX_FRAMES_IN_FLIGHT {
            this.rebind_tints(device, frame);
        }
        this.rebind_atlas(device, atlas);
        this
    }

    fn rebind_tints(&mut self, device: &rhi::backend::Device, frame: usize) {
        self.tint_sets[frame].replace(
            device,
            self.tint_layout,
            &[(
                0,
                rhi::backend::BindingResource::storage(
                    self.tints.buffer(frame),
                    self.tints.byte_capacity(frame),
                ),
            )],
        );
    }

    pub fn rebind_atlas(&mut self, device: &rhi::backend::Device, atlas: &TextureAtlas) {
        self.atlas_set.replace(
            device,
            self.atlas_layout,
            &util::texture_binding(atlas.texture.handle(), self.atlas_sampler),
        );
    }

    /// A group binding `texture` where the atlas goes, for a draw that
    /// samples its own texture (`bind_texture`).
    pub fn texture_group(
        &self,
        device: &rhi::backend::Device,
        texture: rhi::backend::TextureHandle,
    ) -> rhi::backend::BindGroup {
        util::create_texture_group(device, self.atlas_layout, texture, self.atlas_sampler)
    }

    /// Binds `group` (or the atlas, for `None`) for the draws that follow.
    pub fn bind_texture(
        &self,
        pass: &rhi::backend::RenderPassEncoder,
        group: Option<rhi::backend::BindGroup>,
    ) {
        pass.set_bind_groups(1, &[group.unwrap_or(self.atlas_set)]);
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        let bytes = bytemuck::bytes_of(uniform);
        self.camera_buffers[frame].write(bytes);
    }

    /// Eternal: the tint palette's layout, for a pack's core item program.
    pub fn tint_layout(&self) -> rhi::backend::BindGroupLayout {
        self.tint_layout
    }

    /// Eternal: binds the frame's tint palette at set 3 and its instances,
    /// for a pack's core item program bound with its own groups.
    pub(super) fn bind_core_inputs(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
    ) {
        pass.set_vertex_buffer(1, self.instances.buffer(frame).handle());
    }

    pub(super) fn tint_set(&self, frame: usize) -> rhi::backend::BindGroup {
        self.tint_sets[frame]
    }

    fn atlas_sampler(&self) -> rhi::backend::Sampler {
        self.atlas_sampler
    }

    /// Binds `pipeline` with the frame's groups and instance buffer; call
    /// after `begin_frame`.
    pub fn bind(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        pipeline: rhi::backend::RenderPipeline,
    ) {
        pass.set_pipeline(&pipeline);
        pass.set_bind_groups(
            0,
            &[
                self.camera_sets[frame],
                self.atlas_set,
                self.tint_sets[frame],
                self.lightmap_set,
            ],
        );
        pass.set_vertex_buffer(1, self.instances.buffer(frame).handle());
    }

    /// Restarts the frame's tint and instance buffers, sized for `items`
    /// copies with `colors` tints between them.
    pub fn begin_frame(
        &mut self,
        device: &rhi::backend::Device,
        frame: usize,
        items: usize,
        colors: usize,
    ) {
        if self.tints.begin_frame(device, frame, colors) {
            self.rebind_tints(device, frame);
        }
        self.instances.begin_frame(device, frame, items);
    }

    /// Queues one copy of a mesh, returning its instance index.
    pub fn push_item(
        &mut self,
        frame: usize,
        model: &Mat4,
        normal_basis: Mat3,
        light: f32,
        tints: &[u32],
        marks: ItemMarks,
    ) -> u32 {
        let tint_base = self.tints.push(frame, tints);
        let instance = ItemInstance::new(
            model,
            normal_basis,
            light,
            [tint_base, tints.len() as u32],
            marks,
        );
        self.instances.push(frame, &[instance])
    }

    /// Eternal: [`Self::push_item`] for each of `items` in `order`, with no
    /// normal basis, its copy's light, tints and marks: the same instances
    /// and tint slices in the same places, written straight into the frame's
    /// buffers in one pass rather than two small writes a copy.
    fn push_items(&mut self, frame: usize, items: &[ItemRenderInfo], order: &[u32]) {
        let colors = order
            .iter()
            .map(|&index| items[index as usize].tints.len())
            .sum();
        let (mut tint_base, mut tint_bytes) = self.tints.claim(frame, colors);
        let stream = self.instances.streams();
        let (_, instance_bytes) = self.instances.claim(frame, order.len());
        let mut out = LineWriter::new(
            bytemuck::cast_slice_mut::<u8, ItemInstance>(instance_bytes),
            stream,
        );
        for &index in order {
            let item = &items[index as usize];
            let tints = &item.tints[..];
            let (head, rest) = std::mem::take(&mut tint_bytes).split_at_mut(size_of_val(tints));
            head.copy_from_slice(bytemuck::cast_slice(tints));
            tint_bytes = rest;
            let instance = ItemInstance::new(
                &item.model_matrix,
                Mat3::IDENTITY,
                item.light.lane(),
                [tint_base, tints.len() as u32],
                ItemMarks {
                    outline_color: item.outline_color.unwrap_or(0),
                    overlay: item.overlay,
                },
            );
            out.push(instance);
            tint_base += tints.len() as u32;
        }
        out.finish();
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.camera_buffers);

        self.tints.destroy(device);
        self.instances.destroy(device);
        util::destroy_bind_groups(device, self.tint_sets.drain(..));
        self.atlas_sampler.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.atlas_set.destroy(device);
        self.camera_layout.destroy(device);
        self.atlas_layout.destroy(device);
        self.tint_layout.destroy(device);
    }
}

pub struct ItemEntityPipeline {
    /// Vanilla `ITEM_CUTOUT`: alpha-tested, no blending.
    cutout: rhi::backend::RenderPipeline,
    /// Vanilla `ITEM_TRANSLUCENT`: alpha-tested and blended.
    translucent: rhi::backend::RenderPipeline,
    /// Vanilla `OUTLINE_CULL`, which both item sheets resubmit as.
    outline: rhi::backend::RenderPipeline,
    shared: ItemPipelineShared,
    meshes: HashMap<String, MeshEntry>,
    /// The last `draw`'s glowing copies.
    outline_runs: Vec<Run>,
    /// Eternal: a resource pack's core `item` program, drawing the copies
    /// in vanilla's place ([`core_item`]); the targets to build it for and
    /// the textures it samples.
    core: Option<core_item::CoreItem>,
    targets: rhi::backend::PipelineTargets,
    core_textures: core_item::CoreItemTextures,
    /// Eternal: by head key, for [`HEAD_SKIN_ITEM_PREFIX`] items.
    head_skins: HashMap<String, HeadSkin>,
    /// Eternal: foil items' second draw.
    glint: super::item_glint::GlintPass,
    /// Eternal: what stacks and block states resolved to, while these meshes
    /// and head skins last.
    draw_memo: draw_memo::ItemDrawMemo,
    /// Eternal: the last `draw`'s upload order, which the next keeps when
    /// it still holds ([`order_by_mesh`]).
    order: Vec<u32>,
    /// Eternal: `draw`'s sort keys, kept for their allocation.
    keyed: Vec<SortKey>,
    /// Eternal: `draw`'s meshes by item ([`resolve_meshes`]), and by name
    /// address, kept for their allocations.
    resolved: Vec<Option<ResolvedMesh>>,
    resolved_by_name: HashMap<usize, Option<ResolvedMesh>>,
    /// Eternal: counts `draw`s, to tell which meshes were drawn lately.
    clock: u64,
    /// Eternal: how many meshes are of on-demand combinations.
    combination_meshes: usize,
    /// Eternal: a shader pack drew this frame's cutout, unskinned copies
    /// ([`Self::draw_pack`]): [`Self::draw`] leaves them out.
    pub pack_drew: bool,
    /// Eternal: freed combination meshes a frame in flight may still read,
    /// for the renderer to destroy once none can ([`Self::take_evicted`]).
    evicted: Vec<rhi::backend::Buffer>,
}

impl ItemEntityPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        atlas: &TextureAtlas,
        lightmap: &Lightmap,
    ) -> Self {
        let shared = ItemPipelineShared::new(device, atlas, lightmap, "item_entity");
        let (lightmap_texture, lightmap_sampler) = lightmap.texture();
        let core_textures = core_item::CoreItemTextures {
            atlas: atlas.texture.handle(),
            atlas_sampler: shared.atlas_sampler(),
            lightmap: lightmap_texture,
            lightmap_sampler,
        };
        let (cutout, translucent) = create_world_pipelines(device, targets, shared.pipeline_layout);
        let glint = super::item_glint::GlintPass::new(
            device,
            targets,
            &shared,
            rhi::FrontFace::Ccw,
            true,
            atlas.size,
        );

        Self {
            cutout,
            translucent,
            outline: create_outline_pipeline(device, shared.pipeline_layout),
            shared,
            meshes: HashMap::new(),
            outline_runs: Vec::new(),
            core: None,
            targets,
            core_textures,
            head_skins: HashMap::new(),
            glint,
            draw_memo: draw_memo::ItemDrawMemo::default(),
            order: Vec::new(),
            keyed: Vec::new(),
            resolved: Vec::new(),
            resolved_by_name: HashMap::new(),
            clock: 0,
            combination_meshes: 0,
            pack_drew: false,
            evicted: Vec::new(),
        }
    }

    /// Eternal: the buffers of combination meshes freed since the last call;
    /// destroy them once no frame in flight can read them.
    pub fn take_evicted(&mut self) -> Vec<rhi::backend::Buffer> {
        std::mem::take(&mut self.evicted)
    }

    /// Eternal: past [`COMBINATION_MESHES_KEPT`] combination meshes, frees
    /// the least recently drawn of those not looked up in the last two
    /// `draw`s, down to three quarters.
    fn evict_combinations(&mut self) {
        if self.combination_meshes <= COMBINATION_MESHES_KEPT {
            return;
        }
        let recent = self.clock.saturating_sub(2);
        let mut idle: Vec<(u64, String)> = self
            .meshes
            .iter()
            .filter(|(name, mesh)| is_combination(name) && mesh.last_used.get() < recent)
            .map(|(name, mesh)| (mesh.last_used.get(), name.clone()))
            .collect();
        idle.sort_unstable();
        let excess = self.combination_meshes - COMBINATION_MESHES_KEPT * 3 / 4;
        for (_, name) in idle.into_iter().take(excess) {
            if let Some(mesh) = self.meshes.remove(&name) {
                self.evicted.push(mesh.buffer);
                self.combination_meshes -= 1;
            }
        }
    }

    /// Eternal: the resolved draws kept for these meshes.
    pub fn draw_memo(&mut self) -> &mut draw_memo::ItemDrawMemo {
        &mut self.draw_memo
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        self.shared.update_camera(frame, uniform);
    }

    /// Eternal: loads a resource pack's core `item` program, or drops the
    /// last one when no pack overrides it. The GPU is idle.
    pub fn reload_core_shaders(
        &mut self,
        device: &rhi::backend::Device,
        resources: &dyn eternal_resources::ResourceManager,
    ) {
        if let Some(old) = self.core.take() {
            old.destroy(device);
        }
        self.core =
            core_item::CoreItem::load(device, self.targets, self.shared.tint_layout(), resources);
    }

    /// Eternal: the values [`Self::set_core_frame`] last gave, when a pack
    /// overrides the core item program.
    pub fn core_frame(&self) -> Option<core_item::CoreItemFrame> {
        self.core.as_ref().and_then(core_item::CoreItem::frame)
    }

    /// Eternal: the atlas and lightmap a core item program samples.
    pub fn core_textures(&self) -> core_item::CoreItemTextures {
        self.core_textures
    }

    /// Whether the mesh `name` draws in the translucent layer.
    pub fn is_translucent(&self, name: &str) -> bool {
        self.meshes.get(name).is_some_and(|mesh| mesh.translucent)
    }

    /// Eternal: the world's values a pack's core item program reads this
    /// frame.
    pub fn set_core_frame(&mut self, values: core_item::CoreItemFrame) {
        if let Some(core) = &mut self.core {
            core.set_frame(values);
        }
    }

    fn insert_mesh(
        &mut self,
        device: &rhi::backend::Device,
        name: &str,
        vertices: &[ItemVertex],
        is_3d_model: bool,
        translucent: bool,
    ) {
        let bytes = bytemuck::cast_slice(vertices);
        let buffer = rhi::backend::Buffer::with_data(
            device,
            &format!("item_{name}"),
            bytes,
            rhi::BufferUsages::VERTEX,
        );
        let (bounds_min, bounds_max) = mesh_bounds(vertices);
        self.meshes.insert(
            name.to_string(),
            MeshEntry {
                buffer,
                vertex_count: vertices.len() as u32,
                is_3d_model,
                translucent,
                bounds_min,
                bounds_max,
                last_used: std::cell::Cell::new(self.clock),
                tint_runs: tint_runs(vertices),
            },
        );
        if is_combination(name) {
            self.combination_meshes += 1;
            self.evict_combinations();
        }
    }

    /// `None` if no mesh is built yet, else its 3D-model flag and local bounds.
    pub fn mesh_info(&self, name: &str) -> Option<ItemMeshInfo> {
        self.meshes.get(name).map(|m| {
            m.last_used.set(self.clock);
            ItemMeshInfo {
                is_block_model: m.is_3d_model,
                bounds_min: m.bounds_min,
                bounds_max: m.bounds_max,
            }
        })
    }

    /// Eternal: [`Self::mesh_handle`], and for a [`HEAD_SKIN_ITEM_PREFIX`]
    /// name the head mesh and the skin to bind in place of the atlas.
    pub fn skinned_mesh_handle(
        &self,
        name: &str,
    ) -> Option<(
        rhi::backend::BufferHandle,
        u32,
        Option<rhi::backend::BindGroup>,
    )> {
        match name.strip_prefix(HEAD_SKIN_ITEM_PREFIX) {
            Some(key) => {
                let skin = self.head_skins.get(key)?.group;
                let (buffer, count) = self.mesh_handle(super::gui_item::PLAYER_HEAD_SKIN_MESH)?;
                Some((buffer, count, Some(skin)))
            }
            None => {
                let (buffer, count) = self.mesh_handle(name)?;
                Some((buffer, count, None))
            }
        }
    }

    pub fn mesh_handle(&self, name: &str) -> Option<(rhi::backend::BufferHandle, u32)> {
        self.meshes.get(name).map(|m| {
            m.last_used.set(self.clock);
            (m.buffer.handle(), m.vertex_count)
        })
    }

    pub fn ensure_mesh(
        &mut self,
        device: &rhi::backend::Device,
        name: &str,
        model: &BakedModel,
        uv_map: &AtlasUVMap,
    ) {
        self.ensure_quads_mesh(device, name, model.quads.iter(), uv_map);
    }

    /// [`Self::ensure_mesh`] from loose quads: a block state's model parts.
    pub fn ensure_quads_mesh<'q>(
        &mut self,
        device: &rhi::backend::Device,
        name: &str,
        mut quads: impl Iterator<Item = &'q BakedQuad> + Clone,
        uv_map: &AtlasUVMap,
    ) {
        if self.meshes.contains_key(name) {
            return;
        }
        let vertices = build_item_mesh(quads.clone(), |texture| uv_map.region(texture));
        if !vertices.is_empty() {
            let translucent = quads.any(|quad| uv_map.region(quad.texture).translucent);
            self.insert_mesh(device, name, &vertices, true, translucent);
        }
    }

    /// `model` as a mesh that samples the whole of whatever texture is bound
    /// in place of the atlas: a player head drawn with a player's skin.
    pub fn ensure_skin_mesh(
        &mut self,
        device: &rhi::backend::Device,
        name: &str,
        model: &BakedModel,
    ) {
        if self.meshes.contains_key(name) {
            return;
        }
        let vertices = build_item_mesh(model.quads.iter(), |_| AtlasRegion::UNIT);
        if !vertices.is_empty() {
            // Eternal: blended, as vanilla draws a profiled head
            // (`entityTranslucent`), so the hat's translucent pixels show.
            self.insert_mesh(device, name, &vertices, true, true);
        }
    }

    pub fn ensure_flat_mesh(
        &mut self,
        device: &rhi::backend::Device,
        name: &str,
        layers: &[Option<String>],
        uv_map: &AtlasUVMap,
    ) {
        if self.meshes.contains_key(name) {
            return;
        }

        let mut vertices = Vec::new();
        let mut translucent = false;
        for (layer, texture_key) in layers.iter().enumerate() {
            let Some(texture_key) = texture_key.as_deref() else {
                continue;
            };
            if !uv_map.has_region(texture_key) {
                continue;
            }
            let region = uv_map.get_region(texture_key);
            translucent |= region.translucent;
            // layerN is tintindex N; the shader leaves ones past the palette
            // untinted.
            let tint_index = Some(layer as u32);
            let mut layer_vertices = uv_map
                .sprite_alpha_mask(texture_key)
                .map(|mask| build_extruded_item_mask(mask, region, tint_index))
                .unwrap_or_else(|| build_flat_quad(region, tint_index));
            vertices.append(&mut layer_vertices);
        }
        if !vertices.is_empty() {
            self.insert_mesh(device, name, &vertices, false, translucent);
        }
    }

    /// Cutout meshes first, then translucent ones, as vanilla's item sheets
    /// are ordered. Each item's copies, being consecutive, draw as one
    /// instanced call; nothing is reordered.
    // TODO: vanilla also outlines glowing item entities (`submitItem` into the
    // outline target); the colour can ride in `ItemInstance`.
    /// Eternal: whether [`Self::draw`] has anything left to draw after this
    /// frame's pack draw: a glint, or a copy the pack leaves out. Then the
    /// pack's depth must be copied for it to test against.
    pub fn late_draws(&self, items: &[ItemRenderInfo]) -> bool {
        if !self.pack_drew || self.core.is_some() {
            return !items.is_empty();
        }
        items.iter().any(|item| {
            (item.glint && self.glint.ready())
                || self
                    .meshes
                    .get(&*item.item_name)
                    .is_none_or(|mesh| !pack_draws(item, mesh.translucent))
        })
    }

    pub fn draw(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        items: &[ItemRenderInfo],
    ) {
        self.clock += 1;
        self.outline_runs.clear();
        // Eternal: this frame's pack draw, if it ran, and none the next.
        let pack_drew = std::mem::take(&mut self.pack_drew);
        if items.is_empty() {
            return;
        }

        let colors = items.iter().map(|item| item.tints.len()).sum();
        // Eternal: and a glint copy of each foil item, after them all.
        let glints = if self.glint.ready() {
            items.iter().filter(|item| item.glint).count()
        } else {
            0
        };
        self.shared
            .begin_frame(device, frame, items.len() + glints, colors);
        // Eternal: each item's mesh looked up once, for the order and every
        // pass's runs.
        let mut resolved = std::mem::take(&mut self.resolved);
        resolve_meshes(
            items,
            &self.meshes,
            &self.head_skins,
            &mut self.resolved_by_name,
            &mut resolved,
        );
        // Eternal: uploaded grouped by mesh (`order_by_mesh`).
        let mut order = std::mem::take(&mut self.order);
        let keys = resolved.iter().map(|mesh| {
            mesh.map(|mesh| MeshKey {
                mesh: mesh.mesh,
                translucent: mesh.translucent,
                skinned: mesh.skin.is_some(),
            })
        });
        order_by_mesh(keys, &mut self.keyed, &mut order);
        self.shared.push_items(frame, items, &order);

        let mut glint_draws = Vec::with_capacity(glints);
        for item in items.iter().filter(|item| glints > 0 && item.glint) {
            let Some((buffer, vertex_count, _)) = self.skinned_mesh_handle(&item.item_name) else {
                continue;
            };
            let instance = self.shared.push_item(
                frame,
                &item.model_matrix,
                Mat3::IDENTITY,
                item.light.lane(),
                &[],
                self.glint.marks_for(&item.item_name),
            );
            glint_draws.push((buffer, vertex_count, instance));
        }

        // Eternal: through a pack's core item program, when there is one.
        let core = match &mut self.core {
            Some(core) => core.begin_frame(device, frame, self.core_textures),
            None => false,
        };
        let pack_drew = pack_drew && !core;
        for (pipeline, translucent) in [(self.cutout, false), (self.translucent, true)] {
            let runs = runs(items, &order, &resolved, |item, mesh| {
                mesh.translucent == translucent
                    && !(pack_drew && pack_draws(item, mesh.translucent))
            });
            if core {
                self.draw_runs_core(pass, frame, pipeline, translucent, &runs);
            } else {
                self.draw_runs(pass, frame, pipeline, &runs);
            }
        }
        if !glint_draws.is_empty() {
            self.glint.bind(pass, &self.shared, frame);
            for (buffer, vertex_count, instance) in glint_draws {
                pass.set_vertex_buffer(0, buffer);
                pass.draw(vertex_count, 1, 0, instance);
            }
            self.shared.bind_texture(pass, None);
        }
        self.outline_runs = runs(items, &order, &resolved, |item, _| {
            item.outline_color.is_some()
        });
        self.order = order;
        self.resolved = resolved;
    }

    /// Eternal: the cutout, unskinned copies through a shader pack's item
    /// program (`gbuffers_entities`), as Iris draws them: the caller begins
    /// the pack's `Items` geometry and binds its sets and the atlas. Sets
    /// [`Self::pack_drew`], so the late [`Self::draw`] leaves them out. Not
    /// with a resource pack's core item program, which draws them all.
    pub fn draw_pack(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        pipeline: rhi::backend::RenderPipeline,
        items: &[ItemRenderInfo],
    ) {
        self.pack_drew = self.core.is_none();
        if !self.pack_drew || items.is_empty() {
            return;
        }
        pass.set_pipeline(&pipeline);
        for item in items {
            let Some(mesh) = self.meshes.get(&*item.item_name) else {
                continue;
            };
            if !pack_draws(item, mesh.translucent) {
                continue;
            }
            mesh.last_used.set(self.clock);
            pass.set_vertex_buffer(0, mesh.buffer.handle());
            for &(first, count, tint_index) in mesh.tint_runs.iter() {
                let tint = item
                    .tints
                    .get(tint_index as usize)
                    .map_or([1.0; 4], |&c| argb_tint(c));
                let uv = [0.0f32, 0.0, 0.1, item.light.lane()];
                let mut bytes = [0u8; 112];
                bytes[..64]
                    .copy_from_slice(bytemuck::cast_slice(&item.model_matrix.to_cols_array()));
                bytes[64..80].copy_from_slice(bytemuck::cast_slice(&tint));
                bytes[80..96].copy_from_slice(bytemuck::cast_slice(&item.overlay));
                bytes[96..112].copy_from_slice(bytemuck::cast_slice(&uv));
                pass.set_push_constants(rhi::ShaderStages::VERTEX, 0, &bytes);
                pass.draw(count, 1, first, 0);
            }
        }
    }

    /// Whether the last `draw` left any glowing copy to outline.
    pub fn has_outlines(&self) -> bool {
        !self.outline_runs.is_empty()
    }

    /// The last `draw`'s glowing copies, into the outline target's pass.
    pub fn draw_outlines(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        self.draw_runs(pass, frame, self.outline, &self.outline_runs);
    }

    fn draw_runs(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        pipeline: rhi::backend::RenderPipeline,
        runs: &[Run],
    ) {
        if runs.is_empty() {
            return;
        }
        self.shared.bind(pass, frame, pipeline);
        let mut bound = None;
        for run in runs {
            if run.skin != bound {
                self.shared.bind_texture(pass, run.skin);
                bound = run.skin;
            }
            pass.set_vertex_buffer(0, run.buffer);
            pass.draw(run.vertex_count, run.count, 0, run.first);
        }
        if bound.is_some() {
            self.shared.bind_texture(pass, None);
        }
    }

    /// Eternal: [`Self::draw_runs`] through the pack's core item program;
    /// runs with a skin of their own (heads) keep vanilla's `pipeline`.
    fn draw_runs_core(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        pipeline: rhi::backend::RenderPipeline,
        translucent: bool,
        runs: &[Run],
    ) {
        let Some(core) = &self.core else {
            return;
        };
        let (plain, skinned): (Vec<&Run>, Vec<&Run>) =
            runs.iter().partition(|run| run.skin.is_none());
        if !plain.is_empty() && core.bind(pass, frame, translucent, self.shared.tint_set(frame)) {
            self.shared.bind_core_inputs(pass, frame);
            for run in plain {
                pass.set_vertex_buffer(0, run.buffer);
                pass.draw(run.vertex_count, run.count, 0, run.first);
            }
        }
        let skinned: Vec<Run> = skinned.into_iter().cloned().collect();
        self.draw_runs(pass, frame, pipeline, &skinned);
    }

    pub fn has_head_skin(&self, key: &str) -> bool {
        self.head_skins.contains_key(key)
    }

    /// Eternal: [`super::gui_item::GuiItemPipeline::sync_head_skins`] for the
    /// heads drawn in the world.
    pub fn sync_head_skins<'a>(
        &mut self,
        device: &rhi::backend::Device,
        heads: impl IntoIterator<Item = (&'a str, &'a [u8])>,
        retired: &mut util::Retired,
        uploads: &mut util::TextureUploads,
    ) {
        let mut wanted = std::collections::HashSet::new();
        for (key, pixels) in heads {
            wanted.insert(key);
            if !self.head_skins.contains_key(key) {
                // Eternal: a head with this skin now draws it.
                self.draw_memo.clear_items();
                // Eternal: filled on the next frame, without a GPU wait.
                let texture = uploads.create_sampled_texture(device, "head_skin", pixels, 64, 64);
                let group = self.shared.texture_group(device, texture.handle());
                self.head_skins
                    .insert(key.to_owned(), HeadSkin { texture, group });
            }
        }
        let dropped: Vec<HeadSkin> = self
            .head_skins
            .extract_if(|key, _| !wanted.contains(key.as_str()))
            .map(|(_, skin)| skin)
            .collect();
        if !dropped.is_empty() {
            self.draw_memo.clear_items();
        }
        // Eternal: freed once no frame in flight can still draw with them,
        // with no wait for the GPU to go idle.
        for skin in dropped {
            retired.retire(skin.texture, skin.group);
        }
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.destroy_pipelines(device);
        (self.cutout, self.translucent) =
            create_world_pipelines(device, targets, self.shared.pipeline_layout);
        self.glint.recreate_pipeline(device, targets, &self.shared);
        self.targets = targets;
        if let Some(core) = &mut self.core {
            core.recreate_pipelines(device, targets);
        }
    }

    /// Eternal: the glint texture, or none to draw no glint.
    pub fn set_glint_texture(
        &mut self,
        device: &rhi::backend::Device,
        texture: Option<rhi::backend::TextureHandle>,
    ) {
        self.glint.set_texture(device, &self.shared, texture);
    }

    fn destroy_pipelines(&self, device: &rhi::backend::Device) {
        self.cutout.destroy(device);
        self.translucent.destroy(device);
    }

    pub fn rebind_atlas(&mut self, device: &rhi::backend::Device, atlas: &TextureAtlas) {
        self.shared.rebind_atlas(device, atlas);
        self.glint.atlas_px = atlas.size;
        self.core_textures.atlas = atlas.texture.handle();
    }

    pub fn clear_meshes(&mut self, device: &rhi::backend::Device) {
        self.draw_memo.clear();
        for (_, entry) in self.meshes.drain() {
            entry.buffer.destroy(device);
        }
        // Eternal: as the meshes, with the GPU idle.
        for buffer in self.evicted.drain(..) {
            buffer.destroy(device);
        }
        self.combination_meshes = 0;
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        // Eternal: the renderer's drop has waited for the GPU.
        for (_, skin) in self.head_skins.drain() {
            skin.texture.destroy(device);
            skin.group.destroy(device);
        }
        self.glint.destroy(device);
        self.clear_meshes(device);
        self.destroy_pipelines(device);
        self.outline.destroy(device);
        if let Some(core) = self.core.take() {
            core.destroy(device);
        }
        self.shared.destroy(device);
    }
}

/// Local-space bounds of a baked item mesh before its display transform.
/// Empty meshes report a degenerate box at the origin.
fn mesh_bounds(vertices: &[ItemVertex]) -> (glam::Vec3, glam::Vec3) {
    if vertices.is_empty() {
        return (glam::Vec3::ZERO, glam::Vec3::ZERO);
    }

    let mut min = glam::Vec3::splat(f32::INFINITY);
    let mut max = glam::Vec3::splat(f32::NEG_INFINITY);
    for vertex in vertices {
        let position = glam::Vec3::from_array(vertex.position);
        min = min.min(position);
        max = max.max(position);
    }
    (min, max)
}

/// Vanilla stores a cardinal `BakedQuad.direction()` even when an element
/// rotation makes the geometric normal oblique, `UP` for a degenerate quad.
fn cardinal_normal(positions: &[[f32; 3]; 4]) -> glam::Vec3 {
    let direction = direction_from_positions(positions).unwrap_or(Direction::Up);
    glam::Vec3::from_array(direction.offset().map(|v| v as f32))
}

const NO_ITEM_TINT: u32 = u32::MAX;

fn tint_index_or_none(index: Option<u32>) -> u32 {
    index.unwrap_or(NO_ITEM_TINT)
}

/// `model`'s quads, each texture's UVs placed in the region `region_of` gives.
fn build_item_mesh<'q>(
    quads: impl Iterator<Item = &'q BakedQuad>,
    region_of: impl Fn(TextureId) -> AtlasRegion,
) -> Vec<ItemVertex> {
    let mut vertices = Vec::new();
    for quad in quads {
        let region = region_of(quad.texture);
        let u_span = region.u_max - region.u_min;
        let v_span = region.v_max - region.v_min;
        let tint_index = tint_index_or_none(quad.tint_index.get());
        let normal = pack_normal(cardinal_normal(&quad.positions));

        for i in [0, 1, 2, 2, 3, 0] {
            let p = quad.positions[i];
            vertices.push(ItemVertex {
                position: [p[0] - 0.5, p[1] - 0.5, p[2] - 0.5],
                tex_coords: [
                    region.u_min + quad.uvs[i][0] * u_span,
                    region.v_min + quad.uvs[i][1] * v_span,
                ],
                // Held/GUI item rendering still consumes the baked shade byte.
                // The dropped-item world shader ignores it and instead uses
                // the baked cardinal normal, matching vanilla's item shader.
                light_tint: eternal_terrain::chunk::mesher::pack_light_byte_tint(
                    quad.shade_light,
                    eternal_terrain::chunk::mesher::PACKED_WHITE_SHIFTED,
                ),
                normal,
                tint_index,
            });
        }
    }
    vertices
}

#[cfg(test)]
fn build_extruded_item(img: &image::RgbaImage, region: AtlasRegion) -> Vec<ItemVertex> {
    let w = img.width();
    let h = img.height();
    let mask = SpriteAlphaMask {
        width: w,
        height: h,
        frames: vec![img.pixels().map(|pixel| pixel[3] != 0).collect()],
    };
    build_extruded_item_mask(&mask, region, None)
}

fn build_extruded_item_mask(
    mask: &SpriteAlphaMask,
    region: AtlasRegion,
    tint_index: Option<u32>,
) -> Vec<ItemVertex> {
    let w = mask.width as i32;
    let h = mask.height as i32;
    let mut vertices = Vec::new();

    let px = 1.0 / w as f32;
    let py = 1.0 / h as f32;
    let u_span = region.u_max - region.u_min;
    let v_span = region.v_max - region.v_min;
    let z_min = 7.5 / 16.0 - 0.5;
    let z_max = 8.5 / 16.0 - 0.5;
    let tint_index = tint_index_or_none(tint_index);

    let front = [
        [-0.5, -0.5, z_max],
        [0.5, -0.5, z_max],
        [0.5, 0.5, z_max],
        [-0.5, -0.5, z_max],
        [0.5, 0.5, z_max],
        [-0.5, 0.5, z_max],
    ];
    let front_uvs = [
        [region.u_min, region.v_max],
        [region.u_max, region.v_max],
        [region.u_max, region.v_min],
        [region.u_min, region.v_max],
        [region.u_max, region.v_min],
        [region.u_min, region.v_min],
    ];
    for i in 0..6 {
        vertices.push(ItemVertex {
            position: front[i],
            tex_coords: front_uvs[i],
            light_tint: eternal_terrain::chunk::mesher::pack_light_tint(
                1.0,
                eternal_terrain::chunk::mesher::PACKED_WHITE_SHIFTED,
            ),
            normal: pack_normal(glam::Vec3::Z),
            tint_index,
        });
    }

    let back = [
        [0.5, -0.5, z_min],
        [-0.5, -0.5, z_min],
        [-0.5, 0.5, z_min],
        [0.5, -0.5, z_min],
        [-0.5, 0.5, z_min],
        [0.5, 0.5, z_min],
    ];
    // Vanilla's generated-item NORTH face uses UVs [16, 0, 0, 16].
    // With the north-face winding below that preserves the sprite's model-space
    // orientation: x=+0.5 samples the right side of the sprite, just like the
    // SOUTH face. Mirroring these UVs makes an asymmetric back silhouette no
    // longer line up with the generated side faces.
    let back_uvs = [
        [region.u_max, region.v_max],
        [region.u_min, region.v_max],
        [region.u_min, region.v_min],
        [region.u_max, region.v_max],
        [region.u_min, region.v_min],
        [region.u_max, region.v_min],
    ];
    for i in 0..6 {
        vertices.push(ItemVertex {
            position: back[i],
            tex_coords: back_uvs[i],
            light_tint: eternal_terrain::chunk::mesher::pack_light_tint(
                1.0,
                eternal_terrain::chunk::mesher::PACKED_WHITE_SHIFTED,
            ),
            normal: pack_normal(glam::Vec3::NEG_Z),
            tint_index,
        });
    }

    for y in 0..h {
        for x in 0..w {
            let top_exposed = mask.has_exposed_edge(x, y, x, y - 1);
            let bottom_exposed = mask.has_exposed_edge(x, y, x, y + 1);
            let left_exposed = mask.has_exposed_edge(x, y, x - 1, y);
            let right_exposed = mask.has_exposed_edge(x, y, x + 1, y);
            if !(top_exposed || bottom_exposed || left_exposed || right_exposed) {
                continue;
            }
            let fx = x as f32 * px - 0.5;
            let fy = 0.5 - (y + 1) as f32 * py;
            let fx1 = fx + px;
            let fy1 = fy + py;
            // Vanilla ItemModelGenerator maps each side face from 0.1 to 0.9
            // inside its source pixel, measured across the exact sprite bounds.
            let u0 = region.u_min + (x as f32 + 0.1) * px * u_span;
            let u1 = region.u_min + (x as f32 + 0.9) * px * u_span;
            let v0 = region.v_min + (y as f32 + 0.1) * py * v_span;
            let v1 = region.v_min + (y as f32 + 0.9) * py * v_span;

            if top_exposed {
                push_side_quad(
                    &mut vertices,
                    fx,
                    fy1,
                    fx1,
                    fy1,
                    z_min,
                    z_max,
                    [[u0, v0], [u0, v1], [u1, v1], [u1, v0]],
                    0.8,
                    tint_index,
                );
            }
            if bottom_exposed {
                push_side_quad(
                    &mut vertices,
                    fx1,
                    fy,
                    fx,
                    fy,
                    z_min,
                    z_max,
                    [[u1, v1], [u1, v0], [u0, v0], [u0, v1]],
                    0.8,
                    tint_index,
                );
            }
            if left_exposed {
                push_side_quad(
                    &mut vertices,
                    fx,
                    fy,
                    fx,
                    fy1,
                    z_min,
                    z_max,
                    [[u1, v1], [u0, v1], [u0, v0], [u1, v0]],
                    0.8,
                    tint_index,
                );
            }
            if right_exposed {
                push_side_quad(
                    &mut vertices,
                    fx1,
                    fy1,
                    fx1,
                    fy,
                    z_min,
                    z_max,
                    [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
                    0.8,
                    tint_index,
                );
            }
        }
    }

    vertices
}

#[allow(clippy::too_many_arguments)]
fn push_side_quad(
    vertices: &mut Vec<ItemVertex>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    z0: f32,
    z1: f32,
    uvs: [[f32; 2]; 4],
    light: f32,
    tint_index: u32,
) {
    let positions = [[x0, y0, z0], [x0, y0, z1], [x1, y1, z1], [x1, y1, z0]];
    let normal = pack_normal(cardinal_normal(&positions));
    for i in [0, 1, 2, 0, 2, 3] {
        vertices.push(ItemVertex {
            position: positions[i],
            tex_coords: uvs[i],
            light_tint: eternal_terrain::chunk::mesher::pack_light_tint(
                light,
                eternal_terrain::chunk::mesher::PACKED_WHITE_SHIFTED,
            ),
            normal,
            tint_index,
        });
    }
}

fn build_flat_quad(region: AtlasRegion, tint_index: Option<u32>) -> Vec<ItemVertex> {
    let h = 0.5;
    let positions = [
        [-h, -h, 0.0],
        [h, -h, 0.0],
        [h, h, 0.0],
        [-h, -h, 0.0],
        [h, h, 0.0],
        [-h, h, 0.0],
    ];
    let tint_index = tint_index_or_none(tint_index);
    let uvs = [
        [region.u_min, region.v_max],
        [region.u_max, region.v_max],
        [region.u_max, region.v_min],
        [region.u_min, region.v_max],
        [region.u_max, region.v_min],
        [region.u_min, region.v_min],
    ];
    positions
        .iter()
        .zip(uvs.iter())
        .map(|(p, uv)| ItemVertex {
            position: *p,
            tex_coords: *uv,
            light_tint: eternal_terrain::chunk::mesher::pack_light_tint(
                1.0,
                eternal_terrain::chunk::mesher::PACKED_WHITE_SHIFTED,
            ),
            normal: pack_normal(glam::Vec3::Z),
            tint_index,
        })
        .collect()
}

/// Eternal: the item meshes' vertex and instance layouts, for the glint.
/// Eternal: an item mesh's vertices alone, which a shader pack's item
/// program reads (with the block-entity push constants in place of an
/// instance).
pub const ITEM_VERTEX_BUFFER: rhi::VertexBufferLayout<'static> = ItemVertex::BUFFER;

pub const ITEM_VERTEX_BUFFERS: &[rhi::VertexBufferLayout<'static>] =
    &[ItemVertex::BUFFER, ItemInstance::BUFFER];

/// The held-item pipeline: lit by `Lighting.Entry.LEVEL`, like dropped items.
pub fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    create_pipeline_impl(device, targets, layout, rhi::FrontFace::Ccw, true, true)
}

/// The dropped-item pipelines: `(cutout, translucent)`.
fn create_world_pipelines(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> (rhi::backend::RenderPipeline, rhi::backend::RenderPipeline) {
    let world =
        |blend| create_pipeline_impl(device, targets, layout, rhi::FrontFace::Ccw, true, blend);
    (world(false), world(true))
}

/// Vanilla `OUTLINE_CULL` for item quads: the silhouette in the outline
/// colour, into the outline target with no depth or blend.
fn create_outline_pipeline(
    device: &rhi::backend::Device,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        super::entity_outline::targets(),
        layout,
        &rhi::RenderPipelineDesc {
            cull_mode: rhi::CullMode::Back,
            front_face: rhi::FrontFace::Ccw,
            ..rhi::RenderPipelineDesc::new(
                "item outline",
                shader::include_shader!("item_outline.vert"),
                shader::include_shader!("entity_outline.frag"),
                &[ItemVertex::BUFFER, ItemInstance::BUFFER],
            )
        },
    )
}

pub fn create_pipeline_with_front_face(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    front_face: rhi::FrontFace,
) -> rhi::backend::RenderPipeline {
    create_pipeline_impl(device, targets, layout, front_face, false, true)
}

fn create_pipeline_impl(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    front_face: rhi::FrontFace,
    world_lighting: bool,
    blend: bool,
) -> rhi::backend::RenderPipeline {
    let vertex_shader: rhi::Shader = if world_lighting {
        shader::include_shader!("item_entity_world.vert")
    } else {
        shader::include_shader!("item_entity.vert")
    };
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            cull_mode: rhi::CullMode::Back,
            front_face,
            // Vanilla 26.2's DepthStencilState.DEFAULT is inclusive
            // GREATER_THAN_OR_EQUAL under reversed-Z. Pomme uses conventional
            // depth here, so the equivalent comparison is LESS_OR_EQUAL. The
            // equality case matters where generated front/back planes meet
            // their per-pixel extrusion walls at the exact same depth.
            depth: Some(rhi::DepthState::WRITE),
            blend: blend.then_some(rhi::BlendState::OVER_REPLACE_ALPHA),
            ..rhi::RenderPipelineDesc::new(
                "item entity",
                vertex_shader,
                shader::include_shader!("item_entity.frag"),
                &[ItemVertex::BUFFER, ItemInstance::BUFFER],
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eternal: a wall of frames, frame and item interleaved, uploads each
    /// mesh's cut-out copies together, in order; translucent ones keep their
    /// place after them, and skinned heads stay apart.
    #[test]
    fn cut_out_copies_group_by_mesh_and_translucent_ones_keep_their_order() {
        let cut = |mesh| {
            Some(MeshKey {
                mesh,
                translucent: false,
                skinned: false,
            })
        };
        let clear = |mesh| {
            Some(MeshKey {
                mesh,
                translucent: true,
                skinned: false,
            })
        };
        let head = Some(MeshKey {
            mesh: 1,
            translucent: false,
            skinned: true,
        });
        let keys = [
            cut(1),
            cut(2),
            clear(9),
            cut(1),
            None,
            cut(2),
            clear(8),
            head,
            cut(1),
        ];
        let mut order = vec![42];
        let mut keyed = Vec::new();
        order_by_mesh(keys.into_iter(), &mut keyed, &mut order);
        assert_eq!(order, [0, 3, 8, 7, 1, 5, 2, 6, 4]);
        // Eternal: the next frame's same copies keep the order unsorted.
        order_by_mesh(keys.into_iter(), &mut keyed, &mut order);
        assert_eq!(order, [0, 3, 8, 7, 1, 5, 2, 6, 4]);
    }

    /// Eternal: a kept order is used only while the keys rise along it;
    /// otherwise the copies sort afresh, as with no order kept.
    #[test]
    fn a_kept_order_is_used_only_while_it_still_sorts() {
        let cut = |mesh| {
            Some(MeshKey {
                mesh,
                translucent: false,
                skinned: false,
            })
        };
        let sorted = |keys: &[Option<MeshKey>]| {
            let mut order = Vec::new();
            order_by_mesh(keys.iter().copied(), &mut Vec::new(), &mut order);
            order
        };
        let mut keyed = Vec::new();
        let mut order = Vec::new();
        let first = [cut(1), cut(2), cut(1)];
        order_by_mesh(first.into_iter(), &mut keyed, &mut order);
        assert_eq!(order, [0, 2, 1]);
        // The meshes swapped places: the kept order no longer sorts.
        let swapped = [cut(2), cut(1), cut(2)];
        order_by_mesh(swapped.into_iter(), &mut keyed, &mut order);
        assert_eq!(order, sorted(&swapped));
        assert_eq!(order, [1, 0, 2]);
        // One copy more or fewer is another list.
        let more = [cut(2), cut(1), cut(2), cut(1)];
        order_by_mesh(more.into_iter(), &mut keyed, &mut order);
        assert_eq!(order, [1, 3, 0, 2]);
        // An order with an index out of range or twice is never kept.
        let one = [cut(1)];
        let mut stale = vec![7];
        order_by_mesh(one.into_iter(), &mut keyed, &mut stale);
        assert_eq!(stale, [0]);
        let two = [cut(1), cut(1)];
        let mut twice = vec![0, 0];
        order_by_mesh(two.into_iter(), &mut keyed, &mut twice);
        assert_eq!(twice, [0, 1]);
    }

    #[test]
    fn rising_keys_are_checked_along_the_order() {
        let keyed: [SortKey; 3] = [(0, 5, 0, 0), (0, 1, 0, 1), (1, 0, 0, 2)];
        assert!(rises_along(&keyed, &[1, 0, 2]));
        assert!(!rises_along(&keyed, &[0, 1, 2]));
        assert!(!rises_along(&keyed, &[1, 0]));
        assert!(!rises_along(&keyed, &[1, 1, 2]));
        assert!(!rises_along(&keyed, &[1, 0, 3]));
        assert!(rises_along(&[], &[]));
    }

    #[test]
    fn item_instance_attributes_cover_the_struct() {
        let attributes = ItemInstance::BUFFER.attributes;
        let last = attributes.last().unwrap();
        // item_instance.glsl's last location.
        assert_eq!(last.location, 15);
        assert_eq!(
            (last.offset + last.format.size()) as usize,
            size_of::<ItemInstance>()
        );
    }

    #[test]
    fn item_instance_normals_stay_perpendicular_under_scale() {
        let model = Mat4::from_scale_rotation_translation(
            glam::Vec3::new(2.0, -1.0, 0.5),
            glam::Quat::from_rotation_y(0.7),
            glam::Vec3::new(1.0, 2.0, 3.0),
        );
        let marks = ItemMarks {
            outline_color: 0xFF0000,
            ..ItemMarks::default()
        };
        let instance = ItemInstance::new(&model, Mat3::IDENTITY, 0.8, [3, 2], marks);
        let normal_matrix = glam::Mat3::from_cols_array(&instance.normal_matrix);
        let (normal, tangent) = (glam::Vec3::Y, glam::Vec3::new(1.0, 0.0, 1.0));
        let surface = glam::Mat3::from_mat4(model) * tangent;
        assert!((normal_matrix * normal).dot(surface).abs() < 1e-5);
        assert_eq!(instance.light, 0.8);
        assert_eq!(instance.tints, [3, 2]);
    }

    fn unpack_uv(vertex: &ItemVertex) -> [f32; 2] {
        vertex.tex_coords
    }

    fn assert_uvs_near(vertices: &[ItemVertex], expected: &[[f32; 2]]) {
        assert_eq!(vertices.len(), expected.len());
        for (vertex, expected) in vertices.iter().zip(expected) {
            let actual = unpack_uv(vertex);
            assert!(
                (actual[0] - expected[0]).abs() <= f32::EPSILON
                    && (actual[1] - expected[1]).abs() <= f32::EPSILON,
                "UV {actual:?} differs from expected {expected:?}"
            );
        }
    }

    fn unpack_normal(vertex: &ItemVertex) -> glam::Vec3 {
        glam::Vec3::new(
            vertex.normal[0] as f32 / 127.0,
            vertex.normal[1] as f32 / 127.0,
            vertex.normal[2] as f32 / 127.0,
        )
    }

    #[test]
    fn extruded_item_side_faces_wind_outward() {
        let image = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
        let vertices = build_extruded_item(&image, AtlasRegion::UNIT);
        let expected_normals = [
            glam::Vec3::Y,
            glam::Vec3::NEG_Y,
            glam::Vec3::NEG_X,
            glam::Vec3::X,
        ];

        assert_eq!(vertices.len(), 36);
        for (face, expected) in vertices[12..]
            .as_chunks::<6>()
            .0
            .iter()
            .zip(expected_normals)
        {
            let p0 = glam::Vec3::from_array(face[0].position);
            let p1 = glam::Vec3::from_array(face[1].position);
            let p2 = glam::Vec3::from_array(face[2].position);
            let normal = (p1 - p0).cross(p2 - p0);
            assert!(
                normal.dot(expected) > 0.0,
                "side face normal {normal:?} points away from {expected:?}"
            );
        }
    }

    #[test]
    fn extruded_item_carries_vanilla_cardinal_normals() {
        let image = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
        let vertices = build_extruded_item(&image, AtlasRegion::UNIT);
        let expected = [
            glam::Vec3::Z,
            glam::Vec3::NEG_Z,
            glam::Vec3::Y,
            glam::Vec3::NEG_Y,
            glam::Vec3::NEG_X,
            glam::Vec3::X,
        ];

        for (face, expected) in vertices.as_chunks::<6>().0.iter().zip(expected) {
            for vertex in face {
                assert_eq!(unpack_normal(vertex), expected);
            }
        }
    }

    #[test]
    fn baked_quad_normal_matches_vanilla_closest_cardinal_direction() {
        let angle = 22.5_f32.to_radians();
        let normal = glam::Vec3::new(angle.sin(), 0.0, angle.cos());
        let tangent = glam::Vec3::X * angle.cos() - glam::Vec3::Z * angle.sin();
        let up = glam::Vec3::Y;
        let p0 = -tangent * 0.5 - up * 0.5;
        let p1 = tangent * 0.5 - up * 0.5;
        let p2 = tangent * 0.5 + up * 0.5;
        let p3 = -tangent * 0.5 + up * 0.5;
        let mut positions = [p0.to_array(), p1.to_array(), p2.to_array(), p3.to_array()];

        // Ensure the synthetic winding points along the intended oblique
        // normal.
        if eternal_game::world::block::model::quad_normal(&positions)
            .unwrap()
            .dot(normal)
            < 0.0
        {
            positions.reverse();
        }
        assert_eq!(cardinal_normal(&positions), glam::Vec3::Z);
    }

    #[test]
    fn generated_item_layer_preserves_arbitrary_tint_index() {
        let mask = SpriteAlphaMask {
            width: 1,
            height: 1,
            frames: vec![vec![true]],
        };
        let vertices = build_extruded_item_mask(&mask, AtlasRegion::UNIT, Some(37));
        assert!(!vertices.is_empty());
        assert!(vertices.iter().all(|vertex| vertex.tint_index == 37));
        assert!(
            vertices
                .iter()
                .all(|vertex| { vertex.light_tint.to_le_bytes()[1..] == [255, 255, 255] })
        );
    }

    #[test]
    fn untinted_item_vertices_use_tint_index_sentinel() {
        let mask = SpriteAlphaMask {
            width: 1,
            height: 1,
            frames: vec![vec![true]],
        };
        let vertices = build_extruded_item_mask(&mask, AtlasRegion::UNIT, None);
        assert!(
            vertices
                .iter()
                .all(|vertex| vertex.tint_index == NO_ITEM_TINT)
        );
    }

    #[test]
    fn animated_extrusion_unions_exposed_edges_per_frame() {
        let mask = SpriteAlphaMask {
            width: 2,
            height: 1,
            frames: vec![vec![true, false], vec![false, true]],
        };
        let vertices = build_extruded_item_mask(&mask, AtlasRegion::UNIT, None);

        // Each frame exposes the shared edge from one side, so vanilla emits
        // eight side quads total. Collapsing the frames into one opacity bitmap
        // would incorrectly remove both shared-edge quads and yield 48
        // vertices.
        assert_eq!(vertices.len(), 12 + 8 * 6);
    }

    #[test]
    fn extruded_item_back_face_preserves_sprite_orientation() {
        let image = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
        let vertices = build_extruded_item(&image, AtlasRegion::UNIT);

        assert_uvs_near(
            &vertices[6..12],
            &[
                [1.0, 1.0],
                [0.0, 1.0],
                [0.0, 0.0],
                [1.0, 1.0],
                [0.0, 0.0],
                [1.0, 0.0],
            ],
        );
    }

    #[test]
    fn extruded_item_front_and_back_use_true_sprite_bounds() {
        let image = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
        let region = AtlasRegion {
            u_min: 16.0 / 64.0,
            v_min: 8.0 / 64.0,
            u_max: 32.0 / 64.0,
            v_max: 24.0 / 64.0,
            pixel_rect: [16, 8, 16, 16],
            sprite: 1,
            opaque: true,
            translucent: false,
        };
        let vertices = build_extruded_item(&image, region);

        assert_uvs_near(
            &vertices[..12],
            &[
                [region.u_min, region.v_max],
                [region.u_max, region.v_max],
                [region.u_max, region.v_min],
                [region.u_min, region.v_max],
                [region.u_max, region.v_min],
                [region.u_min, region.v_min],
                [region.u_max, region.v_max],
                [region.u_min, region.v_max],
                [region.u_min, region.v_min],
                [region.u_max, region.v_max],
                [region.u_min, region.v_min],
                [region.u_max, region.v_min],
            ],
        );
    }

    #[test]
    fn extruded_item_side_faces_match_vanilla_pixel_inset_uvs() {
        let image = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
        let vertices = build_extruded_item(&image, AtlasRegion::UNIT);
        let expected = [
            // UP
            [0.1, 0.1],
            [0.1, 0.9],
            [0.9, 0.9],
            [0.1, 0.1],
            [0.9, 0.9],
            [0.9, 0.1],
            // DOWN
            [0.9, 0.9],
            [0.9, 0.1],
            [0.1, 0.1],
            [0.9, 0.9],
            [0.1, 0.1],
            [0.1, 0.9],
            // LEFT / west-facing geometry
            [0.9, 0.9],
            [0.1, 0.9],
            [0.1, 0.1],
            [0.9, 0.9],
            [0.1, 0.1],
            [0.9, 0.1],
            // RIGHT / east-facing geometry
            [0.1, 0.1],
            [0.9, 0.1],
            [0.9, 0.9],
            [0.1, 0.1],
            [0.9, 0.9],
            [0.1, 0.9],
        ];

        assert_uvs_near(&vertices[12..], &expected);
    }
}
