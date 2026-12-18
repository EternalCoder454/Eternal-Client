//! Draw records: pack layers, visibility, variant groups, routes and overlays.

#[allow(unused_imports)]
use super::*;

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
#[derive(Default)]
pub(super) struct Instances {
    pub(super) data: Vec<EntityInstance>,
    pub(super) owners: Vec<usize>,
}

impl Instances {
    pub(super) fn push(&mut self, owner: usize, instance: EntityInstance) {
        self.data.push(instance);
        self.owners.push(owner);
    }

    pub(super) fn len(&self) -> usize {
        self.data.len()
    }
}

/// Copies of `records`' instances whose entity glows, recoloured to its
/// outline colour: vanilla resubmits every outline-affecting render type as
/// its `outline()` type.
pub(super) fn outline_records(
    records: &[&[DrawRecord]],
    vis: &[VisEntity],
    instances: &mut Instances,
) -> Vec<DrawRecord> {
    let mut outline = Vec::new();
    for record in records.iter().copied().flatten() {
        let first_instance = instances.len() as u32;
        for i in record.first_instance..record.first_instance + record.instance_count {
            let owner = instances.owners[i as usize];
            if let Some(color) = vis[owner].info.outline_color {
                let instance = EntityInstance {
                    tint: rgb_tint(color),
                    ..instances.data[i as usize]
                };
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
    pub(super) fn add(
        &mut self,
        variant: &'a MobVariant,
        texture_set: rhi::backend::BindGroup,
        member: Member,
    ) {
        let key = (std::ptr::from_ref(variant) as usize, texture_set);
        let groups = &mut self.groups;
        let gi = *self.index.entry(key).or_insert_with(|| {
            groups.push((variant, texture_set, Vec::new()));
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
        instances: &mut Instances,
        unlit: bool,
    ) -> Vec<DrawRecord> {
        let mut records = Vec::new();
        for (variant, texture_set, members) in &self.groups {
            // Eternal: one buffer for the group, `parts` per member.
            let parts = variant.mesh.model.parts.len();
            let own: Option<Vec<glam::Mat4>> = variant.own_pivots.then(|| {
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
                            if let (Some(o), Some(b)) =
                                (variant.mesh.model.parts.get(*i), base.parts.get(*i))
                            {
                                *r = o.default_rotation + (*r - b.default_rotation);
                            }
                        }
                        a
                    });
                    variant.mesh.model.compute_part_transforms_into(
                        adjusted.as_ref().unwrap_or(&vis[*vi].anim),
                        &mut one,
                    );
                    own.extend_from_slice(&one);
                }
                own
            });
            for (p, (start, part_count)) in variant.mesh.model.part_ranges.iter().enumerate() {
                if *part_count == 0 {
                    continue;
                }
                let first_instance = instances.len() as u32;
                for (k, (vi, tint, overlay, uv)) in members.iter().enumerate() {
                    let part = match &own {
                        Some(own) => own[k * parts + p],
                        None => vis[*vi].part_transforms[p],
                    };
                    let model = vis[*vi].entity_mat * part;
                    let light = if unlit {
                        UNLIT_LANE
                    } else {
                        vis[*vi].info.light.lane()
                    };
                    instances.push(
                        *vi,
                        EntityInstance {
                            model: model.to_cols_array_2d(),
                            tint: *tint,
                            overlay_color: *overlay,
                            uv_params: [uv[0], uv[1], ENTITY_ALPHA_CUTOFF, light],
                        },
                    );
                }
                records.push(DrawRecord {
                    texture_set: *texture_set,
                    // Eternal: only the variant's own texture has its maps.
                    pbr: variant
                        .pbr
                        .as_ref()
                        .filter(|_| *texture_set == variant.texture_set)
                        .map(|[normal, _]| normal.handle()),
                    vertex_buffer: variant.mesh.vertex_buffer.handle(),
                    part_start: *start,
                    part_count: *part_count,
                    first_instance,
                    instance_count: members.len() as u32,
                });
            }
        }
        records
    }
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
