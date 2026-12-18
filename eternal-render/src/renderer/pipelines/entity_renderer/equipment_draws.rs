//! Armour and equipment draws for one entity.

#[allow(unused_imports)]
use super::*;

impl EntityRenderer {
    /// A player draws its fetched skin on a variant of that skin's model, or
    /// else `DefaultPlayerSkin.get(uuid)`'s variant.
    pub(super) fn effective_variant_index(&self, info: &EntityRenderInfo) -> u32 {
        if info.entity_kind != EntityKind::Player {
            return info.variant_index;
        }
        let index = match (self.player_skin(info), info.player_uuid) {
            (Some(skin), _) if skin.slim => 0,
            (Some(_), _) => default_skin::SLIM_COUNT,
            (None, Some(uuid)) => default_skin::index(&uuid),
            (None, None) => default_skin::STEVE,
        };
        index as u32
    }

    /// Texture set and tint of each drawn equipment layer, in submit order.
    pub fn armor_layers<'a>(
        &'a self,
        armor: &'a ArmorRenderInfo,
        slot: usize,
    ) -> impl Iterator<Item = (rhi::backend::BindGroup, [f32; 4])> + 'a {
        self.equipment_layers(armor, move |asset| asset.layers_for(slot))
    }

    /// Vanilla `EquipmentLayerRenderer.renderLayers`: the asset's layers of
    /// one type, skipping those whose colour resolves to 0.
    pub(super) fn equipment_layers<'a>(
        &'a self,
        equipment: &'a ArmorRenderInfo,
        layer_type: impl Fn(&'a ArmorAsset) -> &'a [ArmorTextureLayer] + 'a,
    ) -> impl Iterator<Item = (rhi::backend::BindGroup, [f32; 4])> + 'a {
        self.armor_assets
            .get(&*equipment.asset_id)
            .into_iter()
            .flat_map(layer_type)
            .filter_map(move |layer| {
                armor_layer_tint(layer, equipment).map(|tint| (layer.set, tint))
            })
    }

    pub(super) fn collect_armor_draws(
        &self,
        vis: &[VisEntity<'_>],
        instances: &mut Instances<'_>,
    ) -> Vec<DrawRecord> {
        let mut records = Vec::new();
        // Eternal: every wearer's pieces posed and their layers resolved
        // first, a crowd's across [`pose_pool`]'s threads in runs of
        // wearers, then grouped in wearer order: the same matrices, groups
        // and draws as one wearer after another.
        let wearers = vis.iter().filter(|v| wears_equipment(v.info)).count();
        let runs: Vec<WornRun<'_>> = if wearers < PARALLEL_POSES {
            let hint = self
                .equipment_mats_hint
                .load(std::sync::atomic::Ordering::Relaxed);
            let mut run = WornRun {
                mats: Vec::with_capacity(hint),
                ..WornRun::default()
            };
            self.wear_run(vis, 0..vis.len(), &mut run);
            vec![run]
        } else {
            use rayon::prelude::*;
            let chunk = wear_chunk(vis.len(), pose_pool().current_num_threads());
            pose_pool().install(|| {
                (0..vis.len().div_ceil(chunk))
                    .into_par_iter()
                    .map(|c| {
                        let mut run = WornRun::default();
                        self.wear_run(vis, c * chunk..vis.len().min((c + 1) * chunk), &mut run);
                        run
                    })
                    .collect()
            })
        };
        // Eternal: each equipment layer drawn once per part for every wearer,
        // where it was one draw per part per wearer (a crowd in armour was
        // thousands of one-instance draws). Its members read their matrices
        // from the runs, where each run's were copied into one list.
        let mut batch = EquipmentBatch::default();
        for run in &runs {
            run.add_to(&mut batch);
        }
        // Eternal: one list for every cape, for its answers about the cape's
        // skeleton against each wearer's, where each cape made its own.
        let mut cape_poses = WornPoses::default();
        for (vi, v) in vis.iter().enumerate() {
            self.push_cape_draw(vi, v, &mut cape_poses, instances, &mut records);
            self.push_shoulder_parrot_draws(vi, v, instances, &mut records);
        }
        self.equipment_mats_hint.store(
            runs.iter().map(|run| run.mats.len()).sum(),
            std::sync::atomic::Ordering::Relaxed,
        );
        batch.emit(instances, &mut records);
        records
    }

    /// Eternal: the equipment of `vis[range]`, posed and with its layers,
    /// into `run`, wearer by wearer in vanilla's layer order.
    fn wear_run<'m>(
        &'m self,
        vis: &[VisEntity<'_>],
        range: std::ops::Range<usize>,
        run: &mut WornRun<'m>,
    ) {
        // Eternal: equipment posed once per wearer and skeleton, where it was
        // posed per piece (helmet, chestplate, ...) with fresh allocations.
        let mut poses = WornPoses::default();
        // Eternal: the elytra's, kept between wearers for its answers about
        // the elytra's skeleton; each wearer's pose is still its own.
        let mut wing_poses = WornPoses::default();
        for vi in range {
            let v = &vis[vi];
            if !wears_equipment(v.info) {
                continue;
            }
            poses.next_wearer();
            // Equipment moves with the wearer's own animation.
            let inputs = features::PoseInputs::new(v.info);
            let worn =
                |model: &BakedEntityModel| self.compute_anim(v.entry.anim, model, v.info, &inputs);
            if let Some(decor) = v.info.llama_decor() {
                let mesh = if v.info.is_baby {
                    &self.armor_meshes.baby_llama_decor
                } else {
                    &self.armor_meshes.llama_decor[decor.has_chest as usize]
                };
                let layers = self.equipment_layers(&decor.equipment, |asset| &asset.llama_body);
                run.wear(vi, v, mesh, layers, worn, &mut poses);
            }
            if let Some(harness) = v.info.happy_ghast_harness() {
                let mesh = &self.armor_meshes.happy_ghast_harness[v.info.is_baby as usize];
                let layers = self.equipment_layers(harness, |asset| &asset.happy_ghast_body);
                run.wear(vi, v, mesh, layers, worn, &mut poses);
            }
            if let Some(saddle) = v.info.saddle().filter(|_| !v.info.is_baby)
                && let Some((mesh, layer_type)) = self
                    .armor_meshes
                    .saddle_for(v.info.entity_kind, v.info.is_ridden)
            {
                let layers = self.equipment_layers(saddle, move |asset| {
                    if layer_type == "strider_saddle" {
                        &asset.strider_saddle
                    } else {
                        asset.extra_layers(layer_type)
                    }
                });
                run.wear(vi, v, mesh, layers, worn, &mut poses);
            }
            if let Some(body) = v.info.body_armor().filter(|_| !v.info.is_baby)
                && let Some((mesh, layer_type)) =
                    self.armor_meshes.body_armor_for(v.info.entity_kind)
            {
                let layers =
                    self.equipment_layers(body, move |asset| asset.extra_layers(layer_type));
                run.wear(vi, v, mesh, layers, worn, &mut poses);
            }
            for slot in ARMOR_SUBMIT_ORDER {
                let Some(armor) = &v.info.armor()[slot] else {
                    continue;
                };
                let Some(mesh) =
                    self.armor_meshes
                        .for_entity(v.info.entity_kind, v.info.is_baby, slot)
                else {
                    continue;
                };
                let layers = self.armor_layers(armor, slot);
                run.wear(vi, v, mesh, layers, worn, &mut poses);
            }
            // Vanilla `WingsLayer`: the chest item's `wings` layers.
            if wears_wings(v.info.entity_kind)
                && let Some(chest) = &v.info.armor()[CHEST_SLOT]
            {
                let mesh = &self.armor_meshes.elytra[v.info.is_baby as usize];
                // `WingsLayer.getPlayerElytraTexture`: the profile's own
                // elytra, else its cape while shown, replaces the layers
                // that take the player's texture.
                let player_texture = self.player_skin(v.info).and_then(|skin| {
                    skin.elytra.as_ref().map(|e| e.1).or_else(|| {
                        skin.cape
                            .as_ref()
                            .filter(|_| v.info.skin_parts & SKIN_PART_CAPE != 0)
                            .map(|c| c.1)
                    })
                });
                let layers = self
                    .armor_assets
                    .get(&*chest.asset_id)
                    .into_iter()
                    .flat_map(|asset| &asset.wings)
                    .filter_map(move |layer| {
                        let set = match player_texture {
                            Some(set) if layer.use_player_texture => set,
                            _ => layer.set,
                        };
                        armor_layer_tint(layer, chest).map(|tint| (set, tint))
                    });
                // Eternal: the `elytra` rig, vanilla `ElytraModel.setupAnim`.
                let anim = |model: &BakedEntityModel| {
                    use eternal_models::optifine_entity::anim::{Inputs, Param};
                    let mut inputs = Inputs::default();
                    inputs.set(Param::RigWingX, v.info.elytra_rot.x);
                    inputs.set(Param::RigWingY, v.info.elytra_rot.y);
                    inputs.set(Param::RigWingZ, v.info.elytra_rot.z);
                    inputs.set(
                        Param::RigCrouching,
                        f32::from(u8::from(v.info.is_crouching)),
                    );
                    eternal_models::rig::pose("elytra", model, &inputs)
                };
                // Its own anim, not the wearer's: posed alone.
                wing_poses.next_wearer();
                run.wear(vi, v, mesh, layers, anim, &mut wing_poses);
            }
        }
    }

    /// Vanilla `CapeLayer`: a shown cape on a visible player, unless the
    /// chest item has wings (an elytra draws the cape instead). Nudged out
    /// over a chestplate.
    pub(super) fn push_cape_draw<'m>(
        &'m self,
        vi: usize,
        v: &VisEntity<'_>,
        poses: &mut WornPoses<'m>,
        instances: &mut Instances<'_>,
        records: &mut Vec<DrawRecord>,
    ) {
        if v.info.entity_kind != EntityKind::Player
            || v.info.visibility != Visibility::Visible
            || v.info.skin_parts & SKIN_PART_CAPE == 0
        {
            return;
        }
        let Some((_, cape_set)) = self.player_skin(v.info).and_then(|s| s.cape.as_ref()) else {
            return;
        };
        let chest = v.info.armor()[CHEST_SLOT]
            .as_ref()
            .and_then(|chest| self.armor_assets.get(&*chest.asset_id));
        if chest.is_some_and(|asset| !asset.wings.is_empty()) {
            return;
        }
        // The pose stack's (0, -0.053125, 0.06875), un-flipped.
        let offset = if chest.is_some_and(|asset| !asset.humanoid.is_empty()) {
            glam::Vec3::new(0.0, 0.053125, 0.06875)
        } else {
            glam::Vec3::ZERO
        };
        let mesh = &self.armor_meshes.cape;
        let inputs = features::PoseInputs::new(v.info);
        let cape = &v.info.cape;
        let rotation = entity_model::player_cape_rotation(cape.flap, cape.lean, cape.lean2);
        // The body follows the wearer's pose (`HumanoidModel.setupAnim`).
        let anim = |model: &BakedEntityModel| {
            let mut anim = self.compute_anim(v.entry.anim, model, v.info, &inputs);
            if let Some(idx) = model.parts.iter().position(|p| p.name == "cape") {
                anim.rotation.retain(|(part, _)| *part != idx);
                anim.rotation.push((idx, rotation));
            }
            anim
        };
        // Each cape is posed alone: its anim is its wearer's.
        poses.next_wearer();
        let part_transforms = poses.pose(v, &mesh.model, anim);
        let base = v.entity_mat * glam::Mat4::from_translation(offset);
        for (part, (start, part_count)) in mesh.model.part_ranges.iter().enumerate() {
            if *part_count == 0 {
                continue;
            }
            let first_instance = instances.len() as u32;
            instances.push(
                vi,
                EntityInstance::new(
                    base * part_transforms[part],
                    [1.0; 4],
                    NO_OVERLAY,
                    // `entitySolid`: no alpha test.
                    [0.0, 0.0, 0.0, v.info.light.lane()],
                ),
            );
            records.push(DrawRecord {
                texture_set: *cape_set,
                pbr: None,
                vertex_buffer: mesh.vertex_buffer.handle(),
                part_start: *start,
                part_count: *part_count,
                first_instance,
                instance_count: 1,
            });
        }
    }

    /// Vanilla `ParrotOnShoulderLayer`: each shoulder's parrot, posed
    /// `ON_SHOULDER` with the wearer's head turn, age and walk, sitting
    /// 0.4 out from the middle (lower while crouching).
    pub(super) fn push_shoulder_parrot_draws(
        &self,
        vi: usize,
        v: &VisEntity<'_>,
        instances: &mut Instances<'_>,
        records: &mut Vec<DrawRecord>,
    ) {
        if v.info.entity_kind != EntityKind::Player || v.info.shoulder_parrots == [None; 2] {
            return;
        }
        let Some(entry) = self.mobs.get(&EntityKind::Parrot) else {
            return;
        };
        let mut info = v.info.clone();
        info.entity_kind = EntityKind::Parrot;
        info.is_baby = false;
        info.kind_data = KindData::Parrot(entity_model::ParrotAnims {
            flap_angle: 0.0,
            pose: entity_model::ParrotPose::OnShoulder,
        });
        info.cem_live = Default::default();
        let inputs = features::PoseInputs::new(&info);
        for (side, variant) in v.info.shoulder_parrots.iter().enumerate() {
            let Some(mob) = variant.and_then(|i| entry.adult_variants.get(usize::from(i))) else {
                continue;
            };
            let anim = self.compute_anim(entry.anim, &mob.mesh.model, &info, &inputs);
            let part_transforms = mob.mesh.model.compute_part_transforms(&anim);
            // The pose stack's (left ? 0.4 : -0.4, crouching ? -1.3 : -1.5,
            // 0), un-flipped.
            let x = if side == 0 { -0.4 } else { 0.4 };
            let y = if v.info.is_crouching { 1.3 } else { 1.5 };
            let base = v.entity_mat * glam::Mat4::from_translation(glam::Vec3::new(x, y, 0.0));
            for (part, (start, part_count)) in mob.mesh.model.part_ranges.iter().enumerate() {
                if *part_count == 0 {
                    continue;
                }
                let first_instance = instances.len() as u32;
                instances.push(
                    vi,
                    EntityInstance::new(
                        base * part_transforms[part],
                        [1.0; 4],
                        NO_OVERLAY,
                        [0.0, 0.0, 0.0, v.info.light.lane()],
                    ),
                );
                records.push(DrawRecord {
                    texture_set: mob.texture_set,
                    pbr: mob.pbr.as_ref().map(|maps| maps[0].handle()),
                    vertex_buffer: mob.mesh.vertex_buffer.handle(),
                    part_start: *start,
                    part_count: *part_count,
                    first_instance,
                    instance_count: 1,
                });
            }
        }
    }
}

/// Eternal: whether `info` wears anything [`EntityRenderer::wear_run`]
/// draws: armour (an elytra is a chest item), a saddle, body armour, a
/// llama's carpet or a happy ghast's harness. Wearers of none are skipped,
/// and counted against [`PARALLEL_POSES`].
fn wears_equipment(info: &EntityRenderInfo) -> bool {
    info.armor().iter().any(Option::is_some)
        || info.saddle().is_some()
        || info.body_armor().is_some()
        || info.llama_decor().is_some()
        || info.happy_ghast_harness().is_some()
}

/// Eternal: how many visible entities each of `threads` posing threads
/// takes at a time: a few runs per thread, so one with many wearers in
/// armour stands doesn't hold up the rest, and not so short that each
/// run's start costs more than its work.
fn wear_chunk(entities: usize, threads: usize) -> usize {
    entities.div_ceil(threads.max(1) * 4).max(8)
}

/// Eternal: one piece of equipment in a [`WornRun`].
struct WornPiece<'m> {
    /// Its wearer's index in the frame's visible entities.
    vi: usize,
    /// Its wearer's light lane, looked up on the posing threads.
    light: f32,
    mesh: &'m ArmorMesh,
    /// Its first part matrix in [`WornRun::mats`].
    mats: u32,
    /// Its layers in [`WornRun::layers`], base layer first.
    layers: std::ops::Range<u32>,
}

/// Eternal: a run of wearers' equipment, posed, ahead of
/// [`EquipmentBatch`]'s grouping.
#[derive(Default)]
struct WornRun<'m> {
    /// Every piece's part matrices, entity transform applied.
    mats: Vec<glam::Mat4>,
    pieces: Vec<WornPiece<'m>>,
    /// Every piece's (texture, tint) layers. Eternal: the tint packed here,
    /// on the posing threads, not in the serial grouping ([`Self::add_to`]),
    /// where its four software half-float conversions a layer showed in
    /// that step's own time.
    layers: Vec<(rhi::backend::BindGroup, PackedTint)>,
}

impl<'m> WornRun<'m> {
    /// One equipment piece, posed by `anim`, with its layers; none if it
    /// has no layer to draw.
    // TODO: armor trims and foil (`EquipmentLayerRenderer`) need a trim atlas
    // and an entity glint pass.
    fn wear(
        &mut self,
        vi: usize,
        v: &VisEntity<'_>,
        mesh: &'m ArmorMesh,
        layers: impl Iterator<Item = (rhi::backend::BindGroup, [f32; 4])>,
        anim: impl FnOnce(&BakedEntityModel) -> entity_model::PartAnim,
        poses: &mut WornPoses<'m>,
    ) {
        let first_layer = self.layers.len() as u32;
        self.layers
            .extend(layers.map(|(texture_set, tint)| (texture_set, pack_tint(tint))));
        if self.layers.len() as u32 == first_layer {
            return;
        }
        let mats = self.mats.len() as u32;
        poses.pose_into(v, &mesh.model, anim, &mut self.mats);
        self.pieces.push(WornPiece {
            vi,
            light: v.info.light.lane(),
            mesh,
            mats,
            layers: first_layer..self.layers.len() as u32,
        });
    }

    /// The run's pieces into `batch`, their part matrices read from the
    /// run.
    fn add_to<'r>(&'r self, batch: &mut EquipmentBatch<'r>) {
        for piece in &self.pieces {
            let mats = &self.mats[piece.mats as usize..];
            let layers = &self.layers[piece.layers.start as usize..piece.layers.end as usize];
            for (rank, &(texture_set, tint)) in layers.iter().enumerate() {
                batch.add(
                    piece.mesh,
                    texture_set,
                    rank as u32,
                    (piece.vi, tint, piece.light, mats),
                );
            }
        }
    }
}

/// (visible-entity index, tint, light lane, its run's part matrices from
/// its piece's first).
type EquipmentMember<'r> = (usize, PackedTint, f32, &'r [glam::Mat4]);

/// Eternal: equipment layers grouped by mesh and texture across wearers,
/// so each part is one instanced draw however many wear it. Borrows the
/// [`WornRun`]s, whose part matrices its members read.
#[derive(Default)]
pub(super) struct EquipmentBatch<'r> {
    /// (mesh, texture, layer rank, wearers).
    groups: Vec<(
        &'r ArmorMesh,
        rhi::backend::BindGroup,
        u32,
        Vec<EquipmentMember<'r>>,
    )>,
    /// Eternal: each (mesh, texture, rank)'s group, found by hash: a scan
    /// was quadratic in wearers with textures of their own (a player's
    /// elytra takes its cape).
    index: foldhash::HashMap<(usize, rhi::backend::BindGroup, u32), usize>,
}

impl<'r> EquipmentBatch<'r> {
    fn add(
        &mut self,
        mesh: &'r ArmorMesh,
        texture_set: rhi::backend::BindGroup,
        rank: u32,
        member: EquipmentMember<'r>,
    ) {
        let key = (std::ptr::from_ref(mesh) as usize, texture_set, rank);
        match self.index.get(&key) {
            Some(&gi) => self.groups[gi].3.push(member),
            None => {
                self.index.insert(key, self.groups.len());
                self.groups.push((mesh, texture_set, rank, vec![member]));
            }
        }
    }

    /// The groups' draws, a piece's base layer before those over it (vanilla
    /// submits a wearer's layers in order and they share depth).
    fn emit(mut self, instances: &mut Instances, records: &mut Vec<DrawRecord>) {
        self.groups.sort_by_key(|g| g.2);
        // Eternal: records first, each run's slots counted out, then every
        // instance written in place ([`fill_runs`]).
        let mut runs: Vec<(usize, (usize, &[EquipmentMember<'r>]))> = Vec::new();
        let mut next = instances.len();
        for (mesh, texture_set, _, members) in &self.groups {
            let vertex_buffer = mesh.vertex_buffer.handle();
            for (part, (start, part_count)) in mesh.model.part_ranges.iter().enumerate() {
                if *part_count == 0 {
                    continue;
                }
                runs.push((members.len(), (part, members.as_slice())));
                records.push(DrawRecord {
                    texture_set: *texture_set,
                    pbr: None,
                    vertex_buffer,
                    part_start: *start,
                    part_count: *part_count,
                    first_instance: next as u32,
                    instance_count: members.len() as u32,
                });
                next += members.len();
            }
        }
        // Vanilla equipment is `NO_OVERLAY`: no hurt/death red.
        let no_overlay = pack_overlay(NO_OVERLAY);
        fill_runs(instances, &runs, |&(part, members), k| {
            let (vi, tint, light, mats) = members[k];
            (
                vi,
                EntityInstance::packed(
                    mats[part],
                    tint,
                    no_overlay,
                    [0.0, 0.0, ARMOR_ALPHA_CUTOFF, light],
                ),
            )
        });
    }
}

#[cfg(test)]
mod wear_tests {
    use super::*;

    /// Runs cover every entity, at least eight at a time, a few per thread.
    #[test]
    fn wear_chunks_cover_every_entity_in_a_few_runs_a_thread() {
        for (entities, threads) in [
            (0, 4),
            (1, 4),
            (31, 2),
            (321, 4),
            (321, 8),
            (5000, 8),
            (100, 0),
        ] {
            let chunk = wear_chunk(entities, threads);
            assert!(chunk >= 8, "{entities} {threads}");
            let runs = entities.div_ceil(chunk);
            assert!(runs * chunk >= entities, "{entities} {threads}");
            assert!(runs <= threads.max(1) * 4, "{entities} {threads}");
        }
    }

    /// An entity wearing nothing is skipped.
    #[test]
    fn a_bare_entity_wears_no_equipment() {
        assert!(!wears_equipment(&EntityRenderInfo::default()));
    }
}
