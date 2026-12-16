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
        instances: &mut Instances,
    ) -> Vec<DrawRecord> {
        let mut records = Vec::new();
        // Eternal: equipment posed once per wearer and skeleton, where it was
        // posed per piece (helmet, chestplate, ...) with fresh allocations.
        let mut poses = WornPoses::default();
        for (vi, v) in vis.iter().enumerate() {
            poses.next_wearer();
            // Equipment moves with the wearer's own animation.
            let inputs = features::PoseInputs::new(v.info);
            let worn =
                |model: &BakedEntityModel| self.compute_anim(v.entry.anim, model, v.info, &inputs);
            if let Some(decor) = &v.info.llama_decor {
                let mesh = if v.info.is_baby {
                    &self.armor_meshes.baby_llama_decor
                } else {
                    &self.armor_meshes.llama_decor[decor.has_chest as usize]
                };
                let layers = self.equipment_layers(&decor.equipment, |asset| &asset.llama_body);
                self.push_equipment_draws(
                    vi,
                    v,
                    mesh,
                    layers,
                    worn,
                    &mut poses,
                    instances,
                    &mut records,
                );
            }
            if let Some(harness) = &v.info.happy_ghast_harness {
                let mesh = &self.armor_meshes.happy_ghast_harness[v.info.is_baby as usize];
                let layers = self.equipment_layers(harness, |asset| &asset.happy_ghast_body);
                self.push_equipment_draws(
                    vi,
                    v,
                    mesh,
                    layers,
                    worn,
                    &mut poses,
                    instances,
                    &mut records,
                );
            }
            if let Some(saddle) = v.info.saddle.as_ref().filter(|_| !v.info.is_baby)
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
                self.push_equipment_draws(
                    vi,
                    v,
                    mesh,
                    layers,
                    worn,
                    &mut poses,
                    instances,
                    &mut records,
                );
            }
            if let Some(body) = v.info.body_armor.as_ref().filter(|_| !v.info.is_baby)
                && let Some((mesh, layer_type)) =
                    self.armor_meshes.body_armor_for(v.info.entity_kind)
            {
                let layers =
                    self.equipment_layers(body, move |asset| asset.extra_layers(layer_type));
                self.push_equipment_draws(
                    vi,
                    v,
                    mesh,
                    layers,
                    worn,
                    &mut poses,
                    instances,
                    &mut records,
                );
            }
            for slot in ARMOR_SUBMIT_ORDER {
                let Some(armor) = &v.info.armor[slot] else {
                    continue;
                };
                let Some(mesh) =
                    self.armor_meshes
                        .for_entity(v.info.entity_kind, v.info.is_baby, slot)
                else {
                    continue;
                };
                let layers = self.armor_layers(armor, slot);
                self.push_equipment_draws(
                    vi,
                    v,
                    mesh,
                    layers,
                    worn,
                    &mut poses,
                    instances,
                    &mut records,
                );
            }
            // Vanilla `WingsLayer`: the chest item's `wings` layers.
            if wears_wings(v.info.entity_kind)
                && let Some(chest) = &v.info.armor[CHEST_SLOT]
            {
                let mesh = &self.armor_meshes.elytra[v.info.is_baby as usize];
                let layers = self.equipment_layers(chest, |asset| &asset.wings);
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
                let mut own = WornPoses::default();
                self.push_equipment_draws(
                    vi,
                    v,
                    mesh,
                    layers,
                    anim,
                    &mut own,
                    instances,
                    &mut records,
                );
            }
        }
        records
    }

    /// One draw per part per equipment layer, posed by `anim`.
    // TODO: armor trims and foil (`EquipmentLayerRenderer`) need a trim atlas
    // and an entity glint pass.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_equipment_draws<'m>(
        &self,
        vi: usize,
        v: &VisEntity<'_>,
        mesh: &'m ArmorMesh,
        layers: impl Iterator<Item = (rhi::backend::BindGroup, [f32; 4])>,
        anim: impl FnOnce(&BakedEntityModel) -> entity_model::PartAnim,
        poses: &mut WornPoses<'m>,
        instances: &mut Instances,
        records: &mut Vec<DrawRecord>,
    ) {
        let mut layers = layers.peekable();
        if layers.peek().is_none() {
            return;
        }
        let part_transforms = poses.pose(v, &mesh.model, anim);
        for (texture_set, tint) in layers {
            for (part, (start, part_count)) in mesh.model.part_ranges.iter().enumerate() {
                if *part_count == 0 {
                    continue;
                }
                let first_instance = instances.len() as u32;
                let model = v.entity_mat * part_transforms[part];
                instances.push(
                    vi,
                    EntityInstance {
                        model: model.to_cols_array_2d(),
                        tint,
                        // Vanilla equipment is `NO_OVERLAY`: no hurt/death red.
                        overlay_color: NO_OVERLAY,
                        uv_params: [0.0, 0.0, ARMOR_ALPHA_CUTOFF, v.info.light.lane()],
                    },
                );
                records.push(DrawRecord {
                    texture_set,
                    pbr: None,
                    vertex_buffer: mesh.vertex_buffer.handle(),
                    part_start: *start,
                    part_count: *part_count,
                    first_instance,
                    instance_count: 1,
                });
            }
        }
    }
}
