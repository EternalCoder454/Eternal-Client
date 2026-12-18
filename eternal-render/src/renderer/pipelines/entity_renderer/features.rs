//! Eternal: the entity renderer's side of random and emissive textures and
//! custom models ([`crate::renderer::optifine_entity`]). All of it is loaded
//! with the resources; drawing only picks a bind group by an index the
//! entity carries. With no pack using them, no variant has any of this and
//! the draw takes no branch but a `None` check.

use std::collections::HashMap;
use std::sync::Arc;

use eternal_models::entity_model::BakedEntityModel;
use eternal_models::optifine_entity::anim::{Animations, Inputs, Param};
use eternal_resources::ResourceId;
use eternal_resources::managers::ResourceManager;
use pomme_registry::builtin::EntityKind;

use super::{
    EntityMesh, EntityRenderInfo, EntityRenderer, ItemKind, MeshCache, MobVariant, OverlayKind,
    release_mesh,
};
use crate::renderer::optifine_entity::{self as features, KindRules, PackFiles};
use crate::renderer::{rhi, util};

pub struct GpuTexture {
    texture: rhi::backend::Texture,
    set: rhi::backend::BindGroup,
}

impl GpuTexture {
    fn destroy(self, device: &rhi::backend::Device) {
        self.texture.destroy(device);
        self.set.destroy(device);
    }
}

/// A variant's random and emissive textures.
pub struct VariantEtf {
    /// Its texture's slot among its kind's random textures, if it has any.
    slot: Option<usize>,
    /// Texture `i`'s bind group; `None` draws the variant's own.
    alts: Vec<Option<GpuTexture>>,
    /// Texture `i`'s emissive layer.
    emissive: Vec<Option<GpuTexture>>,
}

impl VariantEtf {
    fn destroy(self, device: &rhi::backend::Device) {
        for t in self.alts.into_iter().chain(self.emissive).flatten() {
            t.destroy(device);
        }
    }
}

/// The model a variant isn't drawing now: vanilla's while its custom one
/// draws, and the other way round. Swapped in whole.
pub struct VariantCem {
    /// Eternal: shared, as [`MobVariant::mesh`] is, with the variants whose
    /// custom model came out the same.
    mesh: Arc<EntityMesh>,
    /// The jem's own texture; `None` keeps the variant's.
    texture: Option<(rhi::backend::Texture, rhi::backend::BindGroup)>,
    /// The random and emissive textures that go with `texture`.
    etf: Option<Box<VariantEtf>>,
    /// The animations of the model above.
    anim: Option<Arc<Animations>>,
}

/// What the renderer has loaded.
#[derive(Default)]
pub struct FeatureState {
    pub rules: Arc<KindRules>,
    /// Whether the variants with a custom model draw it now.
    pub cem_shown: bool,
    any_emissive: bool,
}

impl FeatureState {
    pub fn any_emissive(&self) -> bool {
        self.any_emissive
    }
}

fn entry_base_variants(entry: &super::MobEntry) -> impl Iterator<Item = &MobVariant> {
    entry
        .adult_variants
        .iter()
        .chain(entry.baby_variants.iter().flatten())
}

fn variants_mut(entry: &mut super::MobEntry) -> impl Iterator<Item = (&mut MobVariant, bool)> {
    entry
        .adult_variants
        .iter_mut()
        .map(|v| (v, false))
        .chain(entry.baby_variants.iter_mut().flatten().map(|v| (v, true)))
        .chain(
            entry
                .adult_overlays
                .iter_mut()
                .flatten()
                .chain(entry.baby_overlays.iter_mut().flatten())
                .map(|v| (v, false)),
        )
}

/// The texture a variant's keys resolve to, as `load_entity_texture` picks.
fn resolved_key(resources: &dyn ResourceManager, keys: &[ResourceId]) -> Option<ResourceId> {
    keys.iter()
        .find(|k| resources.get_resource(k).ok().flatten().is_some())
        .cloned()
}

fn load_gpu(
    r: &EntityRenderer,
    device: &rhi::backend::Device,
    resources: &dyn ResourceManager,
    key: &ResourceId,
    sampler: rhi::backend::Sampler,
) -> Option<GpuTexture> {
    let (pixels, w, h) = util::load_asset_png(resources, key)?;
    let texture = util::create_sampled_texture(device, "entity_texture", &pixels, w, h);
    let set = util::create_texture_group(device, r.texture_layout, texture.handle(), sampler);
    Some(GpuTexture { texture, set })
}

impl EntityRenderer {
    /// Loads the pack's random and emissive textures and custom models onto
    /// the variants. The variants hold vanilla's textures and models (a
    /// fresh build, or [`Self::unload_entity_features`] first).
    pub fn load_entity_features(
        &mut self,
        device: &rhi::backend::Device,
        resources: &dyn ResourceManager,
    ) {
        let started = std::time::Instant::now();
        let files = PackFiles::list(resources);
        let generation = features::bump_generation();
        if files.is_empty() {
            self.features = FeatureState {
                rules: Arc::new(KindRules {
                    generation,
                    ..Default::default()
                }),
                ..Default::default()
            };
            return;
        }
        let mut mobs = std::mem::take(&mut self.mobs);
        // Eternal: one upload per distinct custom mesh.
        let mut meshes = MeshCache::default();
        let mut kinds: HashMap<EntityKind, Vec<Arc<features::RandomTexture>>> = HashMap::new();
        let mut any_emissive = false;
        let (mut models, mut textures) = (0, 0);
        for (&kind, entry) in &mut mobs {
            let mut slots: HashMap<ResourceId, usize> = HashMap::new();
            let name = features::cem_name(kind);
            let adult_jem = files.jem_for(resources, name);
            let baby_jem = files.jem_for(resources, &format!("{name}_baby"));
            let base_count = entry_base_count(entry);
            // Eternal: the layers drawn on the body's own mesh (see
            // `body_mesh_layer`), in `variants_mut`'s order after the bases.
            let layer_plans = body_mesh_layers(entry);
            // Eternal: what a (vanilla mesh, jem, hidden parts) made, so
            // the variants sharing a vanilla mesh apply the jem once; and
            // the animations of a (custom mesh, vanilla mesh, jem).
            let mut applied: HashMap<(usize, usize, Vec<String>), Option<Arc<EntityMesh>>> =
                HashMap::new();
            let mut compiled: HashMap<(usize, usize, usize), Option<Arc<Animations>>> =
                HashMap::new();
            for (i, (variant, baby)) in variants_mut(entry).enumerate() {
                if variant.overlay_kind == OverlayKind::SwirlAdditive
                    || variant.overlay_kind == OverlayKind::WaterMask
                {
                    continue;
                }
                let sampler = self.texture_sampler;
                let base = i < base_count;
                let Some(key) = resolved_key(resources, variant.texture_keys) else {
                    continue;
                };
                let mut etf_for = |key: &ResourceId, r: &EntityRenderer| {
                    let etf = build_etf(
                        r, device, resources, &files, key, base, sampler, &mut slots, &mut kinds,
                        kind,
                    );
                    if let Some(e) = &etf {
                        textures += e.alts.iter().flatten().count();
                        any_emissive |= e.emissive.iter().any(Option::is_some);
                    }
                    etf
                };
                variant.etf = etf_for(&key, self).map(Box::new);

                // Custom models replace base bodies, and the layers vanilla
                // draws on the body's own mesh; other layers follow their
                // poses.
                let layer = if base {
                    None
                } else {
                    match layer_plans.get(i - base_count) {
                        Some(Some(plan)) => Some(plan),
                        _ => continue,
                    }
                };
                let baby = layer.map_or(baby, |plan| plan.baby);
                let jem = if baby {
                    baby_jem.as_ref()
                } else {
                    adult_jem.as_ref()
                };
                let Some((jem, jem_texture)) = jem else {
                    continue;
                };
                // Eternal: warnings name the model.
                let _model = tracing::warn_span!("cem", model = %name, baby).entered();
                let vanilla = layer.map_or(&variant.mesh, |plan| &plan.body);
                let hidden = layer.map(|plan| plan.hidden.clone()).unwrap_or_default();
                let cem_key = (
                    Arc::as_ptr(vanilla) as usize,
                    std::ptr::from_ref(jem) as usize,
                    hidden,
                );
                let mesh = applied.entry(cem_key).or_insert_with(|| {
                    let mut model = features::cem::apply(jem, &vanilla.model)?;
                    if let Some(plan) = layer {
                        hide_parts(&mut model, &plan.hidden);
                    }
                    Some(meshes.get(device, model))
                });
                let Some(mesh) = mesh.clone() else {
                    continue;
                };
                // A layer keeps its own texture and the body's animation.
                let jem_texture = if layer.is_some() { &None } else { jem_texture };
                models += 1;
                let texture = jem_texture
                    .as_ref()
                    .and_then(|t| load_gpu(self, device, resources, t, sampler))
                    .map(|g| (g.texture, g.set));
                let etf = match (&texture, jem_texture) {
                    (Some(_), Some(t)) => etf_for(t, self).map(Box::new),
                    _ => None,
                };
                let anim = if layer.is_some() {
                    None
                } else {
                    // Eternal: `variant.mesh` is still vanilla's here.
                    let anim_key = (
                        Arc::as_ptr(&mesh) as usize,
                        Arc::as_ptr(&variant.mesh) as usize,
                        std::ptr::from_ref(jem) as usize,
                    );
                    compiled
                        .entry(anim_key)
                        .or_insert_with(|| {
                            features::anim::compile_over(
                                jem,
                                &mesh.model,
                                Some(&variant.mesh.model),
                            )
                        })
                        .clone()
                };
                variant.cem = Some(Box::new(VariantCem {
                    anim,
                    mesh,
                    texture,
                    etf,
                }));
            }
            // Eternal: layers are vanilla's meshes, so with a custom base their
            // part transforms are their own (the base's pivots and rest
            // rotations differ: Fresh Animations' sheep body isn't turned).
            let custom_base = entry_base_variants(entry).any(|v| v.cem.is_some());
            if custom_base {
                for v in entry
                    .adult_overlays
                    .iter_mut()
                    .flatten()
                    .chain(entry.baby_overlays.iter_mut().flatten())
                {
                    // Eternal: a layer with the custom model shares the body's
                    // poses as it is.
                    v.own_pivots = v.cem.is_none();
                }
            }
        }
        meshes.release(device);
        self.mobs = mobs;
        self.features = FeatureState {
            rules: Arc::new(KindRules { generation, kinds }),
            cem_shown: false,
            any_emissive,
        };
        self.sync_entity_features();
        tracing::info!(
            "Entity features: {models} custom models, {textures} random textures, emissive {any_emissive}, in {:.1} ms",
            started.elapsed().as_secs_f64() * 1000.0
        );
    }

    /// Frees what [`Self::load_entity_features`] loaded, putting vanilla's
    /// models back.
    pub fn unload_entity_features(&mut self, device: &rhi::backend::Device) {
        if self.features.cem_shown {
            self.swap_custom_models();
        }
        for entry in self.mobs.values_mut() {
            for (variant, _) in variants_mut(entry) {
                if let Some(etf) = variant.etf.take() {
                    etf.destroy(device);
                }
                if let Some(cem) = variant.cem.take() {
                    let VariantCem {
                        mesh, texture, etf, ..
                    } = *cem;
                    release_mesh(device, mesh);
                    if let Some((texture, set)) = texture {
                        texture.destroy(device);
                        set.destroy(device);
                    }
                    if let Some(etf) = etf {
                        etf.destroy(device);
                    }
                }
            }
        }
        self.features = FeatureState::default();
    }

    /// Shows or hides the custom models as Settings asks; at most one swap
    /// per change.
    pub fn sync_entity_features(&mut self) {
        tick_frame();
        self.sync_custom_models();
    }

    /// Eternal: [`Self::sync_entity_features`]'s model swap alone, for
    /// [`Self::pre_pose`], whose poses must be of the models the draw shows;
    /// the frame clock still ticks with the draw.
    pub(super) fn sync_custom_models(&mut self) {
        if self.features.cem_shown != features::custom_models_enabled() {
            self.swap_custom_models();
        }
    }

    fn swap_custom_models(&mut self) {
        // Eternal: the poses so far are of the other models' parts.
        self.anim_memo
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.features.cem_shown = !self.features.cem_shown;
        for entry in self.mobs.values_mut() {
            for (v, _) in variants_mut(entry) {
                let Some(cem) = v.cem.as_deref_mut() else {
                    continue;
                };
                std::mem::swap(&mut v.mesh, &mut cem.mesh);
                std::mem::swap(&mut v.cem_anim, &mut cem.anim);
                if let Some((texture, set)) = &mut cem.texture {
                    std::mem::swap(&mut v.texture, texture);
                    std::mem::swap(&mut v.texture_set, set);
                    std::mem::swap(&mut v.etf, &mut cem.etf);
                }
            }
        }
    }

    /// [`Self::compute_anim`] plus the variant's custom model animations.
    /// Without any this is just that, after one `None` check.
    pub(crate) fn compute_variant_anim(
        &self,
        anim_type: super::AnimationType,
        variant: &MobVariant,
        info: &EntityRenderInfo,
    ) -> eternal_models::entity_model::PartAnim {
        // Eternal: one set of inputs for the vanilla rig and the pack's own
        // animations, built only if either runs.
        let inputs = if variant.cem_anim.is_some() {
            PoseInputs::with_rot_y(info)
        } else {
            PoseInputs::new(info)
        };
        let mut anim = match variant.cem.as_deref() {
            // The custom model is drawn, and `cem.mesh` is vanilla's: pose
            // that, and move each part by how far vanilla turned it from its
            // rest, as EMF does. Vanilla's code sets some parts' angles whole
            // (a cat's body to a quarter turn), which would undo a custom
            // part's own rest rotation.
            Some(cem) if self.features.cem_shown => {
                let vanilla = &cem.mesh.model;
                let mut anim = self.compute_anim(anim_type, vanilla, info, &inputs);
                hide_missing_chests(vanilla, &mut anim);
                for (i, r) in &mut anim.rotation {
                    if let (Some(v), Some(c)) =
                        (vanilla.parts.get(*i), variant.mesh.model.parts.get(*i))
                    {
                        *r = c.default_rotation + (*r - v.default_rotation);
                    }
                }
                anim
            }
            _ => self.compute_anim(anim_type, &variant.mesh.model, info, &inputs),
        };
        if let Some(animations) = &variant.cem_anim {
            animations.apply(&variant.mesh.model, &mut anim, inputs.get());
        }
        anim
    }

    /// The random-texture rules entities choose by, unless Settings turned
    /// them off or no pack has any.
    pub fn entity_texture_rules(&self) -> Option<&Arc<KindRules>> {
        (!self.features.rules.is_empty() && features::random_textures_enabled())
            .then_some(&self.features.rules)
    }
}

/// Eternal: vanilla hides a donkey's, mule's or llama's chests when it has
/// none (`leftChest.visible = false`); ours are baked empty instead, so a
/// pack reading `left_chest.visible` (Fresh Animations draws its own chests
/// by it) would see them shown. Hide the empty ones.
fn hide_missing_chests(
    vanilla: &eternal_models::entity_model::BakedEntityModel,
    anim: &mut eternal_models::entity_model::PartAnim,
) {
    for (i, part) in vanilla.parts.iter().enumerate() {
        if matches!(part.name.as_str(), "left_chest" | "right_chest")
            && vanilla.part_ranges.get(i).is_some_and(|r| r.1 == 0)
            && !anim.scale.iter().any(|s| s.0 == i)
        {
            anim.scale.push((i, glam::Vec3::ZERO));
        }
    }
}

/// How many of `variants_mut`'s first entries are base bodies.
/// Eternal: a layer vanilla draws on the body's own mesh, as the villager's
/// outfit, profession and badge (`VillagerProfessionLayer` uses the parent
/// model), so a custom body model must carry it too, as OptiFine does.
struct BodyMeshLayer {
    baby: bool,
    /// The body's vanilla model, which the custom model is applied to
    /// (Eternal: its mesh, shared rather than copied per layer texture).
    body: Arc<EntityMesh>,
    /// Vanilla parts the layer leaves out (the no-hat outfit's hat).
    hidden: Vec<String>,
}

/// One entry per overlay variant, adult then baby, as `variants_mut` lists
/// them.
fn body_mesh_layers(entry: &super::MobEntry) -> Vec<Option<BodyMeshLayer>> {
    let plan = |body: Option<&MobVariant>, layer: &MobVariant, baby: bool| {
        let body = body?;
        let hidden = body_mesh_layer(&body.mesh.model, &layer.mesh.model)?;
        Some(BodyMeshLayer {
            baby,
            body: Arc::clone(&body.mesh),
            hidden,
        })
    };
    let adult = entry.adult_variants.first();
    let baby = entry.baby_variants.as_ref().and_then(|v| v.first());
    entry
        .adult_overlays
        .iter()
        .flatten()
        .map(|v| plan(adult, v, false))
        .chain(
            entry
                .baby_overlays
                .iter()
                .flatten()
                .map(|v| plan(baby, v, true)),
        )
        .collect()
}

/// `Some(hidden)` when `layer` is `body`'s mesh, part for part, save for
/// parts it leaves empty (named in `hidden`).
fn body_mesh_layer(body: &BakedEntityModel, layer: &BakedEntityModel) -> Option<Vec<String>> {
    if !body.same_part_poses(layer) || body.part_ranges.len() != layer.part_ranges.len() {
        return None;
    }
    fn verts(m: &BakedEntityModel, (start, count): (u32, u32)) -> Option<&[u8]> {
        let range = m.vertices.get(start as usize..(start + count) as usize)?;
        Some(bytemuck::cast_slice(range))
    }
    let mut hidden = Vec::new();
    let mut shared = false;
    for (i, (&b, &l)) in body.part_ranges.iter().zip(&layer.part_ranges).enumerate() {
        if l.1 == 0 {
            if b.1 != 0 {
                hidden.push(body.parts[i].name.clone());
            }
            continue;
        }
        if verts(body, b)? != verts(layer, l)? {
            return None;
        }
        shared = true;
    }
    shared.then_some(hidden)
}

/// Stops drawing the parts named in `names` and everything under them.
fn hide_parts(model: &mut BakedEntityModel, names: &[String]) {
    if names.is_empty() {
        return;
    }
    let hidden_root = |mut i: usize| loop {
        if names.contains(&model.parts[i].name) {
            return true;
        }
        match model.parts[i].parent {
            Some(p) => i = p,
            None => return false,
        }
    };
    let hide: Vec<bool> = (0..model.parts.len()).map(hidden_root).collect();
    for (range, hide) in model.part_ranges.iter_mut().zip(hide) {
        if hide {
            range.1 = 0;
        }
    }
}

fn entry_base_count(entry: &super::MobEntry) -> usize {
    entry.adult_variants.len() + entry.baby_variants.as_ref().map_or(0, Vec::len)
}

#[allow(clippy::too_many_arguments)]
fn build_etf(
    r: &EntityRenderer,
    device: &rhi::backend::Device,
    resources: &dyn ResourceManager,
    files: &PackFiles,
    key: &ResourceId,
    base: bool,
    sampler: rhi::backend::Sampler,
    slots: &mut HashMap<ResourceId, usize>,
    kinds: &mut HashMap<EntityKind, Vec<Arc<features::RandomTexture>>>,
    kind: EntityKind,
) -> Option<VariantEtf> {
    let random = files.random_for(resources, key);
    let ids: Vec<ResourceId> = match &random {
        Some((ids, _)) => ids.clone(),
        None => vec![key.clone()],
    };
    // Emissive layers over base bodies; layers take only random textures.
    let emissive: Vec<Option<GpuTexture>> = ids
        .iter()
        .map(|id| {
            base.then(|| files.emissive_for(id))
                .flatten()
                .and_then(|e| load_gpu(r, device, resources, &e, sampler))
        })
        .collect();
    let has_emissive = emissive.iter().any(Option::is_some);
    let (slot, alts) = match random {
        Some((ids, rules)) => {
            let slot = *slots.entry(key.clone()).or_insert_with(|| {
                let list = kinds.entry(kind).or_default();
                list.push(Arc::new(rules));
                list.len() - 1
            });
            let alts = ids
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    (i > 0 && id != key)
                        .then(|| load_gpu(r, device, resources, id, sampler))
                        .flatten()
                })
                .collect();
            (Some(slot), alts)
        }
        None if has_emissive => (None, vec![None]),
        None => return None,
    };
    Some(VariantEtf {
        slot,
        alts,
        emissive,
    })
}

/// The random texture's index the entity chose for `variant`.
fn choice<'a>(variant: &'a MobVariant, info: &EntityRenderInfo) -> Option<(usize, &'a VariantEtf)> {
    let etf = variant.etf.as_deref()?;
    let index = match (etf.slot, &info.etf_choices) {
        (Some(slot), Some(choices)) => choices.get(slot).copied().unwrap_or(0) as usize,
        _ => 0,
    };
    Some((index, etf))
}

/// The bind group `variant` draws `info` with: its random texture, else its
/// own.
pub fn texture_set(variant: &MobVariant, info: &EntityRenderInfo) -> rhi::backend::BindGroup {
    choice(variant, info)
        .and_then(|(i, etf)| etf.alts.get(i)?.as_ref())
        .map_or(variant.texture_set, |t| t.set)
}

/// The emissive layer `variant` draws over `info`, full-bright.
pub fn emissive_set(
    variant: &MobVariant,
    info: &EntityRenderInfo,
) -> Option<rhi::backend::BindGroup> {
    let (i, etf) = choice(variant, info)?;
    etf.emissive.get(i)?.as_ref().map(|t| t.set)
}

static FRAME: std::sync::Mutex<(Option<std::time::Instant>, f32, u32)> =
    std::sync::Mutex::new((None, 0.0, 0));

/// Marks a new frame for `frame_time` and `frame_counter`.
fn tick_frame() {
    let mut f = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    if let Some(last) = f.0 {
        f.1 = now.duration_since(last).as_secs_f32().min(1.0);
    }
    f.0 = Some(now);
    f.2 = f.2.wrapping_add(1) % 1_000_000;
}

fn frame_clock() -> (f32, u32) {
    let f = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    (f.1, f.2)
}

/// Eternal: an entity's expression inputs, built on first use and shared by
/// its vanilla rig (`eternal_models::rig`), its worn layers and a pack's
/// animations: one engine, one set of inputs.
pub(crate) struct PoseInputs<'a> {
    info: &'a EntityRenderInfo,
    cell: std::cell::OnceCell<Inputs>,
    /// Eternal: whether `rot_y` is wanted: only a pack's animations read it
    /// (no vanilla rig does), and keeping it continuous takes a shared map
    /// the posing threads each looked up for every mob they posed.
    rot_y: bool,
}

impl<'a> PoseInputs<'a> {
    pub(crate) fn new(info: &'a EntityRenderInfo) -> Self {
        Self {
            info,
            cell: std::cell::OnceCell::new(),
            rot_y: false,
        }
    }

    /// [`Self::new`] for a mob whose pack animations run too.
    pub(crate) fn with_rot_y(info: &'a EntityRenderInfo) -> Self {
        Self {
            rot_y: true,
            ..Self::new(info)
        }
    }

    pub(crate) fn get(&self) -> &Inputs {
        self.cell.get_or_init(|| {
            let mut inputs = rig_inputs(self.info);
            if self.rot_y {
                // Eternal: radians and continuous, as Fresh Animations' turn
                // speeds need.
                inputs.set(
                    Param::RotY,
                    eternal_models::optifine_entity::rot::rot_y_radians(
                        self.info.cull_id.unwrap_or(i32::MIN),
                        self.info.body_y_rot_deg,
                    ),
                );
            }
            inputs
        })
    }
}

/// [`anim_inputs`] plus the `rig_*` values only vanilla rigs read.
fn rig_inputs(info: &EntityRenderInfo) -> Inputs {
    let mut inputs = anim_inputs(info);
    inputs.set(
        Param::RigHeadPitch,
        info.head_x_rot_deg_override()
            .unwrap_or(info.head_x_rot_deg),
    );
    inputs.set(Param::RigHeadYOffset, info.head_y_offset());
    inputs.set(Param::RigFlap, info.flap());
    inputs.set(Param::RigFlapSpeed, info.flap_speed());
    inputs.set(Param::RigTentacleAngle, info.tentacle_angle());
    inputs.set(Param::RigSquish, info.squish());
    let happy_ghast = info.happy_ghast();
    inputs.set_bool(Param::RigBodyItem, happy_ghast.has_body_item);
    inputs.set_bool(Param::RigRidden, happy_ghast.is_ridden);
    inputs.set(Param::RigLimbSpeed, info.walk_anim_speed);
    inputs.set(Param::RigAttack, info.attack_time);
    inputs.set_bool(Param::RigCrouching, info.is_crouching);
    inputs.set_bool(Param::RigPassenger, info.is_passenger);
    inputs.set_bool(Param::RigAggressive, info.aggressive);
    inputs.set_bool(Param::RigHoldingBow, info.main_hand == Some(ItemKind::Bow));
    // `getMainHandItemStack() == ItemStack.EMPTY`.
    inputs.set_bool(
        Param::RigRaiseArms,
        !info.is_baby || info.main_hand.is_none_or(|kind| kind == ItemKind::Air),
    );
    inputs.set_bool(Param::RigUnhappy, info.is_unhappy);
    inputs.set_bool(Param::RigCreepy, info.is_creepy);
    inputs.set_bool(Param::RigCarrying, info.layer_block.is_some());
    inputs.set(Param::RigAttackTicks, info.golem_attack_ticks());
    inputs.set(
        Param::RigOfferFlower,
        info.golem_offer_flower_ticks() as f32,
    );
    inputs.set_bool(Param::RigMoving, info.dolphin_moving());
    inputs.set_bool(
        Param::RigPufferfish,
        info.entity_kind == EntityKind::Pufferfish,
    );
    let wither = info.wither();
    inputs.set(Param::RigSidePitchRight, wither.x_head_rots[0]);
    inputs.set(Param::RigSidePitchLeft, wither.x_head_rots[1]);
    inputs.set(
        Param::RigSideYawRight,
        wither.y_head_rots[0] - info.body_y_rot_deg,
    );
    inputs.set(
        Param::RigSideYawLeft,
        wither.y_head_rots[1] - info.body_y_rot_deg,
    );
    let goat = info.goat();
    inputs.set(Param::RigRam, goat.ramming_x_head_rot);
    inputs.set_bool(Param::RigLeftHorn, goat.has_left_horn);
    inputs.set_bool(Param::RigRightHorn, goat.has_right_horn);
    inputs.set(Param::RigStand, info.stand_anim());
    inputs.set(Param::RigNoseSpeed, info.nose_wobble_speed());
    inputs.set_bool(Param::RigHolding, info.main_hand.is_some());
    inputs.set(Param::RigShake, info.arrow_shake());
    let allay = info.allay();
    inputs.set_bool(Param::RigDancing, allay.dancing);
    inputs.set_bool(Param::RigSpinning, allay.spinning);
    inputs.set(Param::RigSpinProgress, allay.spinning_progress);
    inputs.set(Param::RigHoldingProgress, allay.holding_progress);
    inputs.set(Param::RigRowLeft, info.rowing_time_left);
    inputs.set(Param::RigRowRight, info.rowing_time_right);
    // `ParrotPose` in declaration order: flying, standing, sitting, party.
    let parrot = info.parrot();
    inputs.set(Param::RigParrotPose, parrot.pose as u8 as f32);
    inputs.set(Param::RigFlapAngle, parrot.flap_angle);
    let bee = info.bee();
    inputs.set_bool(Param::RigOnGround, bee.is_on_ground);
    inputs.set_bool(Param::RigAngry, bee.is_angry);
    inputs.set(Param::RigTailAngle, info.tail_angle());
    inputs.set(Param::RigHeadRoll, info.head_roll_angle());
    inputs.set(Param::RigWetShake, info.shake_anim());
    inputs.set_bool(Param::RigWolfAngry, info.is_angry());
    inputs.set(Param::RigLieDown, info.lie_down_amount());
    inputs.set(Param::RigLieDownTail, info.lie_down_amount_tail());
    inputs.set(Param::RigRelax, info.relax_state_one_amount());
    inputs.set_bool(Param::RigShowsBottom, info.crystal_shows_bottom());
    let illager = info.illager();
    let piglin = info.piglin();
    let illager_pose = illager.arm_pose as u8;
    let piglin_pose = piglin.arm_pose as u8;
    inputs.set(Param::RigIllagerPose, f32::from(illager_pose));
    inputs.set(Param::RigPiglinPose, f32::from(piglin_pose));
    // The armed state of whichever armed mob this is.
    let (left_handed, ticks_using) = match info.entity_kind {
        EntityKind::Piglin | EntityKind::PiglinBrute | EntityKind::ZombifiedPiglin => {
            (piglin.left_handed, piglin.ticks_using_item)
        }
        _ => (illager.left_handed, illager.ticks_using_item),
    };
    inputs.set_bool(Param::RigLeftHanded, left_handed);
    inputs.set(Param::RigTicksUsing, ticks_using);
    inputs.set_bool(
        Param::RigHasItem,
        info.held_items[left_handed as usize].is_some(),
    );
    inputs.set(Param::RigSwing, info.swing_animation());
    inputs.set(
        Param::RigSpeedValue,
        info.fall_flying.map_or(1.0, |glide| glide.speed_value),
    );
    inputs.set_bool(Param::RigFallFlying, info.fall_flying.is_some());
    inputs.set_bool(
        Param::RigZombified,
        info.entity_kind == EntityKind::ZombifiedPiglin,
    );
    inputs.set(
        Param::RigEquineKind,
        if !info.is_baby {
            0.0
        } else if matches!(info.entity_kind, EntityKind::Donkey | EntityKind::Mule) {
            2.0
        } else {
            1.0
        },
    );
    inputs.set(Param::RigEat, info.eat_anim());
    inputs.set(Param::RigStandAnim, info.stand_anim());
    inputs.set(Param::RigFeeding, info.feeding_anim());
    inputs.set_bool(Param::RigTailSwish, info.animate_tail());
    let panda = info.panda();
    inputs.set_bool(Param::RigPandaUnhappy, panda.is_unhappy);
    inputs.set_bool(Param::RigSneezing, panda.is_sneezing);
    inputs.set(Param::RigSneezeTime, panda.sneeze_time as f32);
    inputs.set_bool(Param::RigEating, panda.is_eating);
    inputs.set_bool(Param::RigScared, panda.is_scared);
    inputs.set(Param::RigSit, panda.sit_amount);
    inputs.set(Param::RigLieOnBack, panda.lie_on_back_amount);
    inputs.set(Param::RigRollAmount, panda.roll_amount);
    let guardian = info.guardian();
    inputs.set(Param::RigSpikes, guardian.spikes);
    inputs.set(Param::RigGuardianTail, guardian.tail);
    if let Some((eye, look_at, direction)) = guardian.look {
        let (up, side) = eternal_models::entity_model::guardian_eye(eye, look_at, direction);
        inputs.set_bool(Param::RigLooking, true);
        inputs.set_bool(Param::RigEyeUp, up);
        inputs.set(Param::RigEyeSide, side);
    }
    inputs.set(Param::RigRoll, bee.roll_amount);
    inputs.set_bool(Param::RigStinger, bee.has_stinger);
    let turtle = info.turtle();
    inputs.set_bool(Param::RigOnLand, turtle.on_land);
    inputs.set_bool(Param::RigLayingEgg, turtle.laying_egg);
    inputs.set_bool(Param::RigHasEgg, turtle.has_egg);
    let stand = info.armor_stand();
    let limbs = [
        [
            Param::RigPoseHeadX,
            Param::RigPoseHeadY,
            Param::RigPoseHeadZ,
        ],
        [
            Param::RigPoseBodyX,
            Param::RigPoseBodyY,
            Param::RigPoseBodyZ,
        ],
        [
            Param::RigPoseLeftArmX,
            Param::RigPoseLeftArmY,
            Param::RigPoseLeftArmZ,
        ],
        [
            Param::RigPoseRightArmX,
            Param::RigPoseRightArmY,
            Param::RigPoseRightArmZ,
        ],
        [
            Param::RigPoseLeftLegX,
            Param::RigPoseLeftLegY,
            Param::RigPoseLeftLegZ,
        ],
        [
            Param::RigPoseRightLegX,
            Param::RigPoseRightLegY,
            Param::RigPoseRightLegZ,
        ],
    ];
    for (pose, params) in stand.poses.iter().zip(&limbs) {
        for (v, p) in pose.iter().zip(params) {
            inputs.set(*p, *v);
        }
    }
    inputs.set(Param::RigStandYaw, stand.y_rot_deg);
    inputs.set_bool(Param::RigShowArms, stand.show_arms);
    inputs.set_bool(Param::RigShowBasePlate, stand.show_base_plate);
    inputs
}

/// What an expression reads of `info`'s entity.
fn anim_inputs(info: &EntityRenderInfo) -> Inputs {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    let live = &info.cem_live;
    let mut i = Inputs::default();
    i.set(Param::LimbSwing, info.walk_anim_pos);
    i.set(Param::LimbSpeed, info.walk_anim_speed);
    i.set(Param::Age, info.age_in_ticks);
    i.set(
        Param::HeadYaw,
        eternal_core::util::wrap_degrees(info.head_y_rot_deg - info.body_y_rot_deg),
    );
    i.set(Param::HeadPitch, info.head_x_rot_deg);
    i.set(Param::PosX, info.position.x as f32);
    i.set(Param::PosY, info.position.y as f32);
    i.set(Param::PosZ, info.position.z as f32);
    let (frame_time, frame_counter) = frame_clock();
    i.set(Param::FrameTime, frame_time);
    i.set(Param::FrameCounter, frame_counter as f32);
    i.set(Param::RotX, info.head_x_rot_deg.to_radians());
    // Eternal: wrapped in f64, so it doesn't step after days of play.
    let ticks = (START.get_or_init(Instant::now).elapsed().as_secs_f64() * 20.0) % 27720.0;
    i.set(Param::Time, ticks as f32);
    i.set(Param::Health, live.health);
    i.set(Param::MaxHealth, live.max_health);
    i.set(Param::HurtTime, f32::from(live.hurt_time));
    i.set_bool(Param::IsHurt, live.hurt_time > 0);
    i.set(Param::DeathTime, info.death_time);
    i.set_bool(Param::IsAlive, info.death_time <= 0.0);
    i.set(Param::SwingProgress, info.swing_animation());
    i.set(Param::Id, info.cull_id.unwrap_or(0) as f32);
    i.set_bool(Param::IsInWater, info.is_in_water);
    i.set_bool(Param::IsOnGround, live.on_ground);
    i.set_bool(Param::IsChild, info.is_baby);
    i.set_bool(Param::IsSneaking, info.is_crouching);
    i.set_bool(Param::IsSprinting, info.is_sprinting);
    i.set_bool(Param::IsAggressive, info.aggressive);
    i.set_bool(Param::IsSitting, info.is_sitting);
    i.set_bool(Param::IsRiding, info.is_passenger);
    i.set_bool(Param::IsRidden, info.is_ridden);
    if let Some(p) = &live.player {
        set_player_inputs(&mut i, info, p);
    }
    i
}

/// A player's own values over the generic ones: the local player's render
/// info carries none of them, and vanilla's rest on other fields.
fn set_player_inputs(
    i: &mut Inputs,
    info: &EntityRenderInfo,
    p: &eternal_models::optifine_entity::anim::PlayerLive,
) {
    // Eternal: each hand's item named once, not once per test (six names a
    // player a pose).
    let names = info.held_items.each_ref().map(|held| {
        held.as_ref()
            .map(|s| format!("{:?}", s.kind).to_lowercase())
    });
    let kind_has = |slot: usize, name: &str| {
        names
            .get(slot)
            .and_then(Option::as_ref)
            .is_some_and(|held| held.contains(name))
    };
    i.set(Param::Age, p.age);
    i.set(Param::SwingProgress, p.swing);
    i.set_bool(Param::IsSprinting, p.sprinting);
    i.set_bool(Param::IsInWater, p.in_water);
    i.set_bool(Param::IsJumping, p.jumping);
    i.set(Param::MoveForward, p.move_forward);
    i.set(Param::MoveStrafing, p.move_strafe);
    i.set_bool(Param::IsUsingItem, p.using_item);
    i.set_bool(Param::IsBlocking, p.blocking);
    i.set_bool(Param::IsRightHanded, p.right_handed);
    let (main, off) = if p.right_handed { (0, 1) } else { (1, 0) };
    i.set_bool(Param::IsHoldingItemRight, info.held_items[0].is_some());
    i.set_bool(Param::IsHoldingItemLeft, info.held_items[1].is_some());
    let swinging = p.swing > 0.0;
    i.set_bool(Param::IsSwingingRightArm, swinging && p.swing_right);
    i.set_bool(Param::IsSwingingLeftArm, swinging && !p.swing_right);
    i.set_bool(Param::IsClimbing, p.climbing);
    i.set_bool(Param::IsCrawling, p.crawling);
    i.set_bool(Param::IsGliding, p.gliding);
    i.set_bool(Param::IsSwimming, p.swimming);
    i.set_bool(Param::NbtFlying, p.flying);
    i.set_bool(Param::NbtSleeping, p.sleeping);
    i.set(Param::FluidDepthUp, p.fluid_depth);
    i.set_bool(Param::MainShield, kind_has(main, "shield"));
    i.set_bool(Param::MainSpear, kind_has(main, "spear"));
    i.set_bool(Param::MainMap, kind_has(main, "map"));
    i.set_bool(Param::OffShield, kind_has(off, "shield"));
    i.set_bool(Param::OffSpear, kind_has(off, "spear"));
    i.set_bool(Param::OffMap, kind_has(off, "map"));
}
