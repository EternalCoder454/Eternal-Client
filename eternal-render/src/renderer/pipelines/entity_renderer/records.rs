//! Draw records: pack layers, visibility, variant groups, routes and overlays.

#[allow(unused_imports)]
use super::*;
use crate::renderer::stream_store::LineWriter;

/// The entity layers a shader pack draws after the opaque ones, each in its
/// own pass through its program (Iris's `IrisPipelines`), in draw order.
#[derive(Clone, Copy)]
pub enum PackLayer {
    /// `entityTranslucentCull`: an invisible mob the viewer sees.
    TranslucentCulled,
    /// `entityTranslucent`.
    Translucent,
    Eyes,
    Swirl,
}

impl PackLayer {
    pub const ALL: [Self; 4] = [
        Self::TranslucentCulled,
        Self::Translucent,
        Self::Eyes,
        Self::Swirl,
    ];

    pub fn geometry(self) -> PackGeometry {
        match self {
            Self::TranslucentCulled | Self::Translucent => PackGeometry::EntitiesTranslucent,
            Self::Eyes => PackGeometry::EntityEyes,
            Self::Swirl => PackGeometry::Entities,
        }
    }
}

/// A culled, drawable entity with its world transform, animation, and the
/// base model's per-part matrices precomputed.
pub(super) struct VisEntity<'a> {
    pub(super) info: &'a EntityRenderInfo,
    pub(super) entry: &'a MobEntry,
    /// Eternal: its base variant, looked up once a frame (a player's is
    /// found by its skin).
    pub(super) variant: &'a MobVariant,
    /// Eternal: the model `part_transforms` poses.
    pub(super) model: &'a BakedEntityModel,
    pub(super) entity_mat: glam::Mat4,
    pub(super) anim: entity_model::PartAnim,
    pub(super) part_transforms: Vec<glam::Mat4>,
    /// Eternal: drawn with a resource pack's model, which its armour and
    /// other worn pieces follow part by part ([`WornPoses::pose`]).
    pub(super) follows_pack: bool,
}

/// One instanced (variant, part) draw: a run of `instance_count` instances from
/// `first_instance` in the per-frame instance buffer.
#[derive(Clone, Copy)]
pub(super) struct DrawRecord {
    pub(super) texture_set: rhi::backend::BindGroup,
    /// Eternal: the texture's LabPBR normal map, which keys its shader pack
    /// sampler set in [`EntityRenderer::pack_pbr_sets`].
    pub(super) pbr: Option<rhi::backend::TextureHandle>,
    pub(super) vertex_buffer: rhi::backend::BufferHandle,
    pub(super) part_start: u32,
    pub(super) part_count: u32,
    pub(super) first_instance: u32,
    pub(super) instance_count: u32,
}

/// The frame's instances, each with the visible entity it belongs to.
pub(super) struct Instances<'b> {
    /// Eternal: the frame's mapped instance buffer, written in place: the
    /// list was built in a `Vec` and copied in whole, 3% of a busy lobby's
    /// frame. The memory is cached, so the outline copies read it back.
    data: &'b mut [EntityInstance],
    /// Every instance's owner, those past `data`'s end included: they're
    /// dropped, but still counted, so the draws keep their places and
    /// `record_pass` leaves out the ones that ran over.
    pub(super) owners: Vec<usize>,
    /// Eternal: [`fill_runs`] writes whole cache lines of instances with
    /// non-temporal stores ([`LineWriter`]), which skip reading each line
    /// in first; `ETERNAL_PERF_OFF=entity_stream` writes them plain, to
    /// compare.
    stream: bool,
}

/// Eternal: whether [`Instances`] stream, read once.
fn stream_instances() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !rhi::perf_off("entity_stream"))
}

impl<'b> Instances<'b> {
    /// Instances written into `data` from its start; `owners` is emptied
    /// and kept for its allocation.
    pub(super) fn new(data: &'b mut [EntityInstance], owners: Vec<usize>) -> Self {
        Self::with_stream(data, owners, stream_instances())
    }

    /// [`Self::new`], streamed or not as `stream` says.
    fn with_stream(data: &'b mut [EntityInstance], mut owners: Vec<usize>, stream: bool) -> Self {
        owners.clear();
        Self {
            data,
            owners,
            stream,
        }
    }

    pub(super) fn push(&mut self, owner: usize, instance: EntityInstance) {
        if let Some(slot) = self.data.get_mut(self.owners.len()) {
            *slot = instance;
        }
        self.owners.push(owner);
    }

    /// How many instances were added, any dropped past [`Self::capacity`]
    /// among them.
    pub(super) fn len(&self) -> usize {
        self.owners.len()
    }

    /// How many fit in the buffer.
    pub(super) fn capacity(&self) -> usize {
        self.data.len()
    }

    /// The `i`th instance, or zeroes for one dropped past the capacity:
    /// anything made from it lands later still, so is dropped too.
    pub(super) fn get(&self, i: usize) -> EntityInstance {
        self.written()
            .get(i)
            .copied()
            .unwrap_or_else(bytemuck::Zeroable::zeroed)
    }

    /// The instances the buffer holds.
    pub(super) fn written(&self) -> &[EntityInstance] {
        &self.data[..self.len().min(self.capacity())]
    }

    /// The owners' list, for the next frame's [`Self::new`].
    pub(super) fn into_owners(self) -> Vec<usize> {
        self.owners
    }
}

/// Copies of `records`' instances whose entity glows, recoloured to its
/// outline colour: vanilla resubmits every outline-affecting render type as
/// its `outline()` type.
pub(super) fn outline_records(
    records: &[&[DrawRecord]],
    vis: &[VisEntity],
    instances: &mut Instances<'_>,
) -> Vec<DrawRecord> {
    let mut outline = Vec::new();
    for record in records.iter().copied().flatten() {
        let first_instance = instances.len() as u32;
        for i in record.first_instance..record.first_instance + record.instance_count {
            let owner = instances.owners[i as usize];
            if let Some(color) = vis[owner].info.outline_color {
                let instance = instances.get(i as usize).with_tint(rgb_tint(color));
                instances.push(owner, instance);
            }
        }
        let instance_count = instances.len() as u32 - first_instance;
        if instance_count > 0 {
            outline.push(DrawRecord {
                first_instance,
                instance_count,
                ..*record
            });
        }
    }
    outline
}

/// (visible-entity index, tint, overlay color, uv scroll) for one instance.
pub(super) type Member = (usize, [f32; 4], [f32; 4], [f32; 2]);

/// Visible entities grouped by variant (its texture; Eternal: variants may
/// share a mesh), so each variant's parts emit one instanced draw covering
/// all its entities. Variants on one mesh stay apart, as their textures do.
#[derive(Default)]
pub(super) struct VariantGroups<'a> {
    groups: Vec<(&'a MobVariant, rhi::backend::BindGroup, Vec<Member>)>,
    /// Eternal: each (variant, texture) pair's first group, found by hash. A
    /// scan of the groups was quadratic in a crowd of players, one group per
    /// skin.
    index: foldhash::HashMap<(usize, rhi::backend::BindGroup), usize>,
}

impl<'a> VariantGroups<'a> {
    pub(super) fn with_capacity(groups: usize) -> Self {
        Self {
            groups: Vec::with_capacity(groups),
            index: foldhash::HashMap::with_capacity_and_hasher(groups, Default::default()),
        }
    }

    pub(super) fn add(
        &mut self,
        variant: &'a MobVariant,
        texture_set: rhi::backend::BindGroup,
        member: Member,
    ) {
        let key = (std::ptr::from_ref(variant) as usize, texture_set);
        let groups = &mut self.groups;
        let gi = *self.index.entry(key).or_insert_with(|| {
            groups.push((variant, texture_set, Vec::with_capacity(4)));
            groups.len() - 1
        });
        self.groups[gi].2.push(member);
    }

    /// Moves `other`'s groups after these, unmerged; a later `add` joins
    /// the first group of its pair, as before.
    pub(super) fn append(&mut self, other: &mut Self) {
        let start = self.groups.len();
        for (i, (variant, texture_set, _)) in other.groups.iter().enumerate() {
            self.index
                .entry((std::ptr::from_ref(*variant) as usize, *texture_set))
                .or_insert(start + i);
        }
        self.groups.append(&mut other.groups);
        other.index.clear();
    }

    /// The groups' draws; `unlit` ones skip the lightmap.
    pub(super) fn emit(
        &self,
        vis: &[VisEntity],
        instances: &mut Instances<'_>,
        unlit: bool,
    ) -> Vec<DrawRecord> {
        if self.groups.is_empty() {
            return Vec::new();
        }
        // Eternal: the stray's and bogged's clothing poses its own parts,
        // worked out first so each member's list can be borrowed below.
        let own: Vec<Option<Vec<glam::Mat4>>> = self
            .groups
            .iter()
            .map(|(variant, _, members)| {
                variant
                    .own_pivots
                    .then(|| own_part_transforms(variant, members, vis))
            })
            .collect();
        // Eternal: what each instance reads of its member, gathered once
        // per member rather than looked up in `vis` once per part.
        let mut packed: Vec<PackedMember> =
            Vec::with_capacity(self.groups.iter().map(|g| g.2.len()).sum());
        let mut group_members = Vec::with_capacity(self.groups.len());
        for ((variant, _, members), own) in self.groups.iter().zip(&own) {
            // Eternal: one buffer for the group, `parts` per member.
            let parts = variant.mesh.model.parts.len();
            let first = packed.len();
            for (k, &(vi, tint, overlay, uv)) in members.iter().enumerate() {
                let v = &vis[vi];
                let light = if unlit {
                    UNLIT_LANE
                } else {
                    v.info.light.lane()
                };
                packed.push(PackedMember {
                    owner: vi,
                    entity_mat: v.entity_mat,
                    parts: match own {
                        Some(own) => &own[k * parts..],
                        None => v.part_transforms.as_slice(),
                    },
                    tint: pack_tint(tint),
                    overlay: pack_overlay(overlay),
                    uv_params: [uv[0], uv[1], ENTITY_ALPHA_CUTOFF, light],
                });
            }
            group_members.push(first..packed.len());
        }
        let mut records = Vec::with_capacity(
            self.groups
                .iter()
                .map(|(v, _, _)| v.mesh.model.part_ranges.len())
                .sum(),
        );
        let mut runs: Vec<(usize, (usize, &[PackedMember<'_>]))> =
            Vec::with_capacity(records.capacity());
        let mut next = instances.len();
        for ((variant, texture_set, members), range) in self.groups.iter().zip(group_members) {
            let members_packed = &packed[range];
            // Eternal: only the variant's own texture has its maps.
            let pbr = variant
                .pbr
                .as_ref()
                .filter(|_| *texture_set == variant.texture_set)
                .map(|[normal, _]| normal.handle());
            let vertex_buffer = variant.mesh.vertex_buffer.handle();
            for (p, (start, part_count)) in variant.mesh.model.part_ranges.iter().enumerate() {
                if *part_count == 0 {
                    continue;
                }
                runs.push((members.len(), (p, members_packed)));
                records.push(DrawRecord {
                    texture_set: *texture_set,
                    pbr,
                    vertex_buffer,
                    part_start: *start,
                    part_count: *part_count,
                    first_instance: next as u32,
                    instance_count: members.len() as u32,
                });
                next += members.len();
            }
        }
        fill_runs(instances, &runs, |&(p, members), k| {
            let m = &members[k];
            (
                m.owner,
                EntityInstance::packed(m.entity_mat * m.parts[p], m.tint, m.overlay, m.uv_params),
            )
        });
        records
    }
}

/// Eternal: one [`Member`] as its instances read it, its model's part
/// transforms borrowed from its entity or the group's own.
struct PackedMember<'p> {
    owner: usize,
    entity_mat: glam::Mat4,
    parts: &'p [glam::Mat4],
    /// Eternal: packed once per member, not once per part.
    tint: PackedTint,
    overlay: PackedOverlay,
    uv_params: [f32; 4],
}

/// Eternal: an `own_pivots` layer's part transforms for each member in
/// turn, `parts` apiece, posed by the member's own animation.
fn own_part_transforms(
    variant: &MobVariant,
    members: &[Member],
    vis: &[VisEntity],
) -> Vec<glam::Mat4> {
    let parts = variant.mesh.model.parts.len();
    let mut own = Vec::with_capacity(members.len() * parts);
    let mut one = Vec::with_capacity(parts);
    for (vi, ..) in members {
        // Eternal: the anim's turns are relative to the base's
        // rest rotations, a custom base's among them; this layer
        // is vanilla's mesh, so carry them over to its own.
        let base = vis[*vi].model;
        let adjusted = (!std::ptr::eq(base, &variant.mesh.model)
            && variant
                .mesh
                .model
                .parts
                .iter()
                .zip(&base.parts)
                .any(|(a, b)| a.default_rotation != b.default_rotation))
        .then(|| {
            let mut a = vis[*vi].anim.clone();
            for (i, r) in &mut a.rotation {
                if let (Some(o), Some(b)) = (variant.mesh.model.parts.get(*i), base.parts.get(*i)) {
                    *r = o.default_rotation + (*r - b.default_rotation);
                }
            }
            a
        });
        variant
            .mesh
            .model
            .compute_part_transforms_into(adjusted.as_ref().unwrap_or(&vis[*vi].anim), &mut one);
        own.extend_from_slice(&one);
    }
    own
}

/// Eternal: the fewest instances one fill hands to the posing threads;
/// below it waking them costs more than they save. A lobby's opaque
/// bodies run to several thousand.
// TODO: measure the break-even point.
const PARALLEL_INSTANCES: usize = 2048;

/// Eternal: appends `runs`' instances to `instances`, run after run, each
/// `len` long, the `k`th of a run being `write(run, k)`'s (owner,
/// instance). The slots are counted out first and filled in place, in the
/// frame's buffer, across the posing threads once there are
/// [`PARALLEL_INSTANCES`] of them; the result is the same as pushing them
/// one by one, those past the buffer's capacity dropped.
pub(super) fn fill_runs<R: Sync>(
    instances: &mut Instances<'_>,
    runs: &[(usize, R)],
    write: impl Fn(&R, usize) -> (usize, EntityInstance) + Sync,
) {
    fill_runs_from(instances, runs, write, PARALLEL_INSTANCES);
}

/// Eternal: the instances one posing thread fills in a row, across runs:
/// cut at the runs' ends instead, a crowd's many short runs would each
/// start and end mid-line, where [`LineWriter`] can't stream.
const FILL_CHUNK: usize = 256;

/// [`fill_runs`], on the posing threads from `parallel_from` instances.
fn fill_runs_from<R: Sync>(
    instances: &mut Instances<'_>,
    runs: &[(usize, R)],
    write: impl Fn(&R, usize) -> (usize, EntityInstance) + Sync,
    parallel_from: usize,
) {
    let total: usize = runs.iter().map(|(len, _)| len).sum();
    if total == 0 {
        return;
    }
    let len = instances.len();
    let capacity = instances.capacity();
    let stream = instances.stream;
    instances.owners.reserve(total);
    // `data` is the slots in the buffer, `owners` (as long or longer) all
    // the owners: the instances past the buffer's end are dropped.
    let mut data = &mut instances.data[len.min(capacity)..(len + total).min(capacity)];
    let mut owners = &mut instances.owners.spare_capacity_mut()[..total];
    if total < parallel_from {
        fill_chunk(
            runs.iter().map(|(n, run)| (run, 0..*n)),
            data,
            owners,
            &write,
            stream,
        );
    } else {
        use rayon::prelude::*;
        // Pieces of runs, `FILL_CHUNK` instances to a chunk (the last
        // fewer), each chunk with its slots and owners.
        let mut pieces: Vec<(&R, std::ops::Range<usize>)> = Vec::new();
        let mut chunks = Vec::with_capacity(total.div_ceil(FILL_CHUNK));
        let mut first_piece = 0;
        let mut in_chunk = 0;
        for (n, run) in runs {
            let mut k = 0;
            while k < *n {
                let take = (n - k).min(FILL_CHUNK - in_chunk);
                pieces.push((run, k..k + take));
                k += take;
                in_chunk += take;
                if in_chunk == FILL_CHUNK {
                    let kept = in_chunk.min(data.len());
                    let (chunk_data, rest_data) = std::mem::take(&mut data).split_at_mut(kept);
                    let (chunk_owners, rest_owners) =
                        std::mem::take(&mut owners).split_at_mut(in_chunk);
                    data = rest_data;
                    owners = rest_owners;
                    chunks.push((first_piece..pieces.len(), chunk_data, chunk_owners));
                    first_piece = pieces.len();
                    in_chunk = 0;
                }
            }
        }
        if in_chunk > 0 {
            chunks.push((first_piece..pieces.len(), data, owners));
        }
        let pieces = &pieces;
        let write = &write;
        super::poses::pose_pool().install(|| {
            chunks.into_par_iter().for_each(|(range, data, owners)| {
                fill_chunk(pieces[range].iter().cloned(), data, owners, write, stream);
            });
        });
    }
    // SAFETY: the chunks' owner slices tile the `total` reserved slots
    // after `len` (each as long as its pieces, which cover every run), and
    // `fill_chunk` checked it wrote every slot of each. A panic in `write`
    // returns before this, leaving the length as it was.
    unsafe {
        instances.owners.set_len(len + total);
    }
}

/// Eternal: one thread's share of [`fill_runs_from`]: `pieces`' instances
/// in order, each a run and a range of its `k`s, into `data` (as many as
/// the buffer has room for) and all their owners into `owners`. The
/// instances go through a [`LineWriter`], which fences its streamed stores
/// when done, before the posing threads' join hands the buffer back.
fn fill_chunk<'r, R: 'r>(
    pieces: impl IntoIterator<Item = (&'r R, std::ops::Range<usize>)>,
    data: &mut [EntityInstance],
    owners: &mut [std::mem::MaybeUninit<usize>],
    write: &impl Fn(&R, usize) -> (usize, EntityInstance),
    stream: bool,
) {
    let kept = data.len();
    let mut out = LineWriter::new(data, stream);
    let mut i = 0;
    for (run, ks) in pieces {
        for k in ks {
            let (owner, instance) = write(run, k);
            if i < kept {
                out.push(instance);
            }
            owners[i] = std::mem::MaybeUninit::new(owner);
            i += 1;
        }
    }
    out.finish();
    // `fill_runs_from`'s `set_len` relies on every owner being written.
    assert_eq!(i, owners.len(), "fill pieces don't cover their owners");
}

/// Group the non-opaque overlays of one kind (body / eyes / swirl) by variant.
/// Where vanilla sends a part of an entity's model.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Route {
    Draw,
    /// The `entityTranslucentCull` body of an invisible mob the viewer sees.
    Translucent,
    /// Only into the outline, for an invisible glowing mob.
    OutlineOnly,
    Skip,
}

/// Eternal: an entity every route below would skip, so it needn't be
/// posed at all: one invisible to the viewer and not glowing (`body_route`
/// skips its body, `layer_route` every layer bar eyes and swirl), with no
/// layers at all (so no eyes or swirl), wearing nothing
/// (`collect_armor_draws`). Servers' floating holograms are such entities:
/// invisible armor stands, often hundreds.
pub(super) fn draws_nothing(info: &EntityRenderInfo, entry: &MobEntry) -> bool {
    info.visibility == Visibility::Hidden
        && info.outline_color.is_none()
        && entry.overlays(info.is_baby).is_empty()
        && info.armor().iter().all(Option::is_none)
        && info.llama_decor().is_none()
        && info.happy_ghast_harness().is_none()
        && info.saddle().is_none()
        && info.body_armor().is_none()
}

/// `LivingEntityRenderer.getRenderType` for the base model.
pub(super) fn body_route(info: &EntityRenderInfo) -> Route {
    match info.visibility {
        Visibility::Visible => Route::Draw,
        Visibility::Seen => Route::Translucent,
        Visibility::Hidden if info.outline_color.is_some() => Route::OutlineOnly,
        Visibility::Hidden => Route::Skip,
    }
}

/// A layer of an invisible mob: most hide (`RenderLayer.
/// coloredCutoutModelCopyLayerRender`), eyes and the energy swirl ignore it,
/// and sheep wool and the slime shell leave their outline.
pub(super) fn layer_route(
    info: &EntityRenderInfo,
    kind: OverlayKind,
    invisible_outline: bool,
) -> Route {
    if info.visibility == Visibility::Visible
        || matches!(
            kind,
            OverlayKind::EyesTranslucent | OverlayKind::SwirlAdditive
        )
    {
        Route::Draw
    } else if invisible_outline && info.outline_color.is_some() {
        Route::OutlineOnly
    } else {
        Route::Skip
    }
}

/// Adds `layer` to `group`, or only to `outline_only`, as `layer_route`
/// sends it.
pub(super) fn add_layer<'a>(
    info: &EntityRenderInfo,
    layer: &'a MobVariant,
    member: Member,
    group: &mut VariantGroups<'a>,
    outline_only: &mut VariantGroups<'a>,
) {
    let texture_set = features::texture_set(layer, info);
    match layer_route(info, layer.overlay_kind, layer.invisible_outline) {
        Route::OutlineOnly => outline_only.add(layer, texture_set, member),
        Route::Skip => {}
        _ => group.add(layer, texture_set, member),
    }
}

pub(super) fn collect_overlays<'a>(
    vis: &[VisEntity<'a>],
    kind: OverlayKind,
    outline_only: &mut VariantGroups<'a>,
) -> VariantGroups<'a> {
    let mut groups = VariantGroups::default();
    for (vi, v) in vis.iter().enumerate() {
        let uv = if kind == OverlayKind::SwirlAdditive {
            swirl_offset(v.info.entity_kind, v.info.age_in_ticks)
        } else {
            [0.0, 0.0]
        };
        // The body layer flashes red with the entity (vanilla passes the hurt
        // overlay coords); the emissive eyes/swirl layers never do.
        let overlay_color = if kind == OverlayKind::BodyTranslucent {
            overlay_color(v.info, 0.0)
        } else {
            NO_OVERLAY
        };
        for slot in 0..v.entry.overlays(v.info.is_baby).len() {
            let overlay =
                v.entry
                    .overlay_variant(v.info.is_baby, slot, v.info.overlay_variants()[slot]);
            if overlay.overlay_kind != kind {
                continue;
            }
            if let Some(tint) = v.info.overlay_tints()[slot] {
                let member = (vi, tint, overlay_color, uv);
                add_layer(v.info, overlay, member, &mut groups, outline_only);
            }
        }
    }
    groups
}

/// Vanilla `EnergySwirlLayer`'s UV scroll: each layer's `xOffset(t) % 1`,
/// and `t * 0.01 % 1`.
pub(super) fn swirl_offset(kind: EntityKind, t: f32) -> [f32; 2] {
    let x = match kind {
        EntityKind::Wither => (t * 0.02).cos() * 3.0,
        _ => t * 0.01,
    };
    [x % 1.0, t * 0.01 % 1.0]
}

/// `LivingEntityRenderer.getOverlayCoords` read from `OverlayTexture`: the
/// hurt row's red, else the white row at `white_overlay_progress`, which only
/// the base model passes; its layers pass 0.
pub(super) fn overlay_color(info: &EntityRenderInfo, white_overlay_progress: f32) -> [f32; 4] {
    if info.has_red_overlay {
        HURT_OVERLAY
    } else {
        white_overlay(white_overlay_progress)
    }
}

/// `OverlayTexture`'s white row at `u(progress)`: how much of the base colour
/// survives the white.
pub fn white_overlay(progress: f32) -> [f32; 4] {
    let u = (progress * 15.0) as i32;
    let survives = ((1.0 - u as f32 / 15.0 * 0.75) * 255.0) as i32;
    [1.0, 1.0, 1.0, survives as f32 / 255.0]
}

#[cfg(test)]
mod fill_tests {
    use super::{EntityInstance, Instances, fill_runs_from};
    use crate::renderer::stream_store::{LINE, Line};

    fn instance(seed: u32, k: usize) -> EntityInstance {
        let f = seed as f32 * 100.0 + k as f32;
        EntityInstance::new(
            glam::Mat4::from_cols_array_2d(&[
                [f, 1.0, 2.0, 0.0],
                [4.0, f, 5.0, 0.0],
                [7.0, 8.0, f, 0.0],
                [3.0, 6.0, 9.0, 1.0],
            ]),
            [f, 0.5, 0.25, 1.0],
            [1.0, 1.0, 1.0, f32::from((k % 256) as u8) / 255.0],
            [0.0, f, 0.5, 240.0],
        )
    }

    fn write(&seed: &u32, k: usize) -> (usize, EntityInstance) {
        (seed as usize * 1000 + k, instance(seed, k))
    }

    /// Instances already in the buffer, as the opaque draws' are before
    /// the armour's.
    fn prefilled(buffer: &mut [EntityInstance]) -> Instances<'_> {
        prefilled_by(buffer, 3, false)
    }

    /// `count` instances already in the buffer, the fills after them
    /// streamed or not.
    fn prefilled_by(buffer: &mut [EntityInstance], count: usize, stream: bool) -> Instances<'_> {
        let mut instances = Instances::with_stream(buffer, Vec::new(), stream);
        for k in 0..count {
            instances.push(usize::MAX - k, instance(999, k));
        }
        instances
    }

    /// A zeroed stand-in for the frame's mapped buffer.
    fn buffer(len: usize) -> Vec<EntityInstance> {
        vec![bytemuck::Zeroable::zeroed(); len]
    }

    fn bytes(instances: &Instances<'_>) -> (Vec<u8>, Vec<usize>) {
        (
            bytemuck::cast_slice(instances.written()).to_vec(),
            instances.owners.clone(),
        )
    }

    /// Runs of uneven length, empty ones among them, as a group whose
    /// members are few beside one that is a crowd.
    fn runs() -> Vec<(usize, u32)> {
        (0..400u32)
            .map(|seed| ((seed as usize * 37) % 23, seed))
            .collect()
    }

    /// Filled in place, serially or across the posing threads, the
    /// instances are those pushed one by one, in the same order.
    #[test]
    fn filled_runs_match_pushed_ones() {
        let runs = runs();
        let total: usize = runs.iter().map(|(len, _)| len).sum();
        assert!(total > 2048, "big enough to split: {total}");

        let mut pushed_buffer = buffer(3 + total);
        let mut pushed = prefilled(&mut pushed_buffer);
        for (len, seed) in &runs {
            for k in 0..*len {
                let (owner, instance) = write(seed, k);
                pushed.push(owner, instance);
            }
        }
        let mut serial_buffer = buffer(3 + total);
        let mut serial = prefilled(&mut serial_buffer);
        fill_runs_from(&mut serial, &runs, write, usize::MAX);
        let mut parallel_buffer = buffer(3 + total);
        let mut parallel = prefilled(&mut parallel_buffer);
        fill_runs_from(&mut parallel, &runs, write, 0);

        assert_eq!(pushed.len(), 3 + total);
        assert_eq!(bytes(&serial), bytes(&pushed));
        assert_eq!(bytes(&parallel), bytes(&pushed));
    }

    /// Past the buffer's end the instances are dropped, filled or pushed
    /// alike, but still counted and owned, so the draws keep their places.
    #[test]
    fn instances_past_capacity_are_dropped_but_counted() {
        let runs = runs();
        let total: usize = runs.iter().map(|(len, _)| len).sum();
        let capacity = 1000;
        assert!(3 + total > capacity);

        let mut whole_buffer = buffer(3 + total);
        let mut whole = prefilled(&mut whole_buffer);
        fill_runs_from(&mut whole, &runs, write, usize::MAX);
        let (whole_bytes, whole_owners) = bytes(&whole);

        let mut pushed_buffer = buffer(capacity);
        let mut pushed = prefilled(&mut pushed_buffer);
        for (len, seed) in &runs {
            for k in 0..*len {
                let (owner, instance) = write(seed, k);
                pushed.push(owner, instance);
            }
        }
        for (parallel_from, stream) in [
            (usize::MAX, false),
            (0, false),
            (usize::MAX, true),
            (0, true),
        ] {
            let mut short_buffer = buffer(capacity);
            let mut short = prefilled_by(&mut short_buffer, 3, stream);
            fill_runs_from(&mut short, &runs, write, parallel_from);
            assert_eq!(short.len(), 3 + total);
            let (short_bytes, short_owners) = bytes(&short);
            assert_eq!(short_owners, whole_owners);
            assert_eq!(
                short_bytes,
                &whole_bytes[..capacity * size_of::<EntityInstance>()]
            );
            assert_eq!(bytes(&short), bytes(&pushed));
        }
        // A dropped instance reads back as zeroes.
        assert_eq!(
            bytemuck::bytes_of(&pushed.get(capacity)),
            bytemuck::bytes_of(&<EntityInstance as bytemuck::Zeroable>::zeroed())
        );
    }

    /// Eternal: streamed, the buffer holds the bytes plain stores write,
    /// from every 4-byte offset into a cache line, after any number of
    /// pushed instances, serially or across the posing threads; the bytes
    /// past the instances are left alone.
    #[test]
    fn streamed_fills_match_plain_ones() {
        let mut runs = runs();
        // A long run, crossing several chunks, and single instances.
        runs.extend([(700, 401), (1, 402), (0, 403), (1, 404)]);
        let total: usize = runs.iter().map(|(len, _)| len).sum();
        let room = 5 + total + 2;
        let size = size_of::<EntityInstance>();
        for offset in 0..LINE / 4 {
            for prefill in [0, 1, 3, 5] {
                for parallel_from in [usize::MAX, 0] {
                    let mut filled = Vec::new();
                    for stream in [false, true] {
                        let mut lines = vec![Line([0xAB; LINE]); (room * size).div_ceil(LINE) + 1];
                        // SAFETY: the lines are plain bytes, borrowed only
                        // through `bytes` from here.
                        let bytes: &mut [u8] = unsafe {
                            std::slice::from_raw_parts_mut(
                                lines.as_mut_ptr().cast(),
                                lines.len() * LINE,
                            )
                        };
                        let buffer: &mut [EntityInstance] = bytemuck::cast_slice_mut(
                            &mut bytes[offset * 4..offset * 4 + room * size],
                        );
                        let mut instances = prefilled_by(buffer, prefill, stream);
                        fill_runs_from(&mut instances, &runs[..200], write, parallel_from);
                        instances.push(7, instance(77, 7));
                        fill_runs_from(&mut instances, &runs[200..], write, parallel_from);
                        assert_eq!(instances.len(), prefill + total + 1);
                        let owners = instances.into_owners();
                        filled.push((bytes.to_vec(), owners));
                    }
                    assert!(
                        filled[0] == filled[1],
                        "offset {offset} prefill {prefill} parallel from {parallel_from}"
                    );
                }
            }
        }
    }

    /// Nothing to fill leaves the buffer alone.
    #[test]
    fn empty_runs_add_nothing() {
        let mut buffer_a = buffer(8);
        let mut instances = prefilled(&mut buffer_a);
        fill_runs_from(&mut instances, &[(0, 1u32), (0, 2)], write, 0);
        let mut buffer_b = buffer(8);
        assert_eq!(bytes(&instances), bytes(&prefilled(&mut buffer_b)));
    }
}
