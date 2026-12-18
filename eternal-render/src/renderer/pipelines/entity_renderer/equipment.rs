//! Mob variants, armour and equipment assets: loading, tints and meshes.

#[allow(unused_imports)]
use super::*;

pub(crate) struct MobVariant {
    pub(super) texture_keys: &'static [ResourceId],
    pub(super) fallback_size: u32,
    /// Eternal: the model and its vertex buffer, shared with every other
    /// variant whose mesh is the same ([`MeshCache`]); the texture below is
    /// the variant's own.
    pub(super) mesh: Arc<EntityMesh>,
    pub(super) texture: rhi::backend::Texture,
    pub(super) texture_set: rhi::backend::BindGroup,
    /// Eternal: the resource pack's LabPBR `_n` and `_s` maps of its
    /// texture, which a shader pack reads as `normals` and `specular`.
    pub(super) pbr: Option<[rhi::backend::Texture; 2]>,
    pub(super) overlay_kind: OverlayKind,
    /// A layer that leaves its outline while its mob is invisible and glows
    /// (vanilla `SheepWoolLayer`, `SlimeOuterLayer`).
    pub(super) invisible_outline: bool,
    /// Overlay whose part poses (pivots/rotations/scales) differ from the
    /// base model's, so its part transforms can't be shared with the base
    /// (stray/bogged clothing: humanoid ±1.9 legs over skeleton ±2.0).
    pub(super) own_pivots: bool,
    /// Eternal: the pack's random and emissive textures for it.
    pub(super) etf: Option<Box<features::VariantEtf>>,
    /// Eternal: the model it isn't drawing, vanilla's or the pack's.
    pub(super) cem: Option<Box<features::VariantCem>>,
    /// Eternal: the animations of the custom model it draws now.
    pub(super) cem_anim: Option<std::sync::Arc<eternal_models::optifine_entity::anim::Animations>>,
}

/// Eternal: a baked model and its vertex buffer. Texture variants used to
/// upload a copy each (a villager's 49 textures, a boat's 22 woods); now every
/// variant whose mesh is the same holds one of these.
pub(crate) struct EntityMesh {
    pub(super) model: BakedEntityModel,
    pub(super) vertex_buffer: rhi::backend::Buffer,
}

/// Eternal: the meshes uploaded so far, by a hash of their vertices, so a
/// mesh built again (another variant list of the same model, or a custom
/// model applied to variants that share a vanilla mesh) takes the first
/// upload. Lives only while variants are built ([`Self::release`]); the
/// variants' `Arc`s are then the meshes' only owners, freed through
/// [`release_mesh`].
#[derive(Default)]
pub(super) struct MeshCache {
    meshes: HashMap<u64, Vec<Arc<EntityMesh>>>,
}

impl MeshCache {
    pub(super) fn get(
        &mut self,
        device: &rhi::backend::Device,
        model: BakedEntityModel,
    ) -> Arc<EntityMesh> {
        let bucket = self.meshes.entry(mesh_hash(&model)).or_default();
        if let Some(mesh) = bucket.iter().find(|m| same_mesh(&m.model, &model)) {
            return Arc::clone(mesh);
        }
        let vertex_buffer = rhi::backend::Buffer::with_data(
            device,
            "entity_vertices",
            bytemuck::cast_slice::<EntityVertex, u8>(&model.vertices),
            rhi::BufferUsages::VERTEX,
        );
        let mesh = Arc::new(EntityMesh {
            model,
            vertex_buffer,
        });
        bucket.push(Arc::clone(&mesh));
        mesh
    }

    /// Lets go of the cache's shares once the variants hold theirs; a mesh
    /// no variant took is freed here.
    pub(super) fn release(self, device: &rhi::backend::Device) {
        for mesh in self.meshes.into_values().flatten() {
            release_mesh(device, mesh);
        }
    }
}

/// Eternal: hashes what [`same_mesh`] compares that varies most, the
/// vertices.
pub(super) fn mesh_hash(model: &BakedEntityModel) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    bytemuck::cast_slice::<EntityVertex, u8>(&model.vertices).hash(&mut hasher);
    model.part_ranges.hash(&mut hasher);
    hasher.finish()
}

/// Eternal: whether two models draw and pose alike everywhere: the same
/// vertices (positions, UVs as the texture size made them, normals), part
/// ranges and skeleton, and the same cubes, which a custom model reads.
/// Anything less and the two keep their own meshes.
pub(super) fn same_mesh(a: &BakedEntityModel, b: &BakedEntityModel) -> bool {
    let cube = |x: &entity_model::ModelCube, y: &entity_model::ModelCube| {
        x.origin == y.origin
            && x.size == y.size
            && x.tex_offset == y.tex_offset
            && x.deformation == y.deformation
            && x.mirror == y.mirror
    };
    bytemuck::cast_slice::<EntityVertex, u8>(&a.vertices)
        == bytemuck::cast_slice::<EntityVertex, u8>(&b.vertices)
        && a.part_ranges == b.part_ranges
        && a.same_part_poses(b)
        && a.parts.iter().zip(&b.parts).all(|(p, q)| {
            p.cubes.len() == q.cubes.len() && p.cubes.iter().zip(&q.cubes).all(|(x, y)| cube(x, y))
        })
}

/// Eternal: drops one holder's share of `mesh`; the last frees its buffer.
/// Every holder lets go through here, so the last one is always seen.
pub(super) fn release_mesh(device: &rhi::backend::Device, mesh: Arc<EntityMesh>) {
    if let Ok(mesh) = Arc::try_unwrap(mesh) {
        mesh.vertex_buffer.destroy(device);
    }
}

pub(super) struct MobEntry {
    pub(super) adult_variants: Vec<MobVariant>,
    pub(super) baby_variants: Option<Vec<MobVariant>>,
    /// Overlay slots, each with its own texture variants
    /// (`overlay_variants[slot]` picks one).
    pub(super) adult_overlays: Vec<Vec<MobVariant>>,
    pub(super) baby_overlays: Vec<Vec<MobVariant>>,
    pub(super) anim: AnimationType,
}

pub(super) struct PlayerSkinTexture {
    pub(super) texture: rhi::backend::Texture,
    pub(super) set: rhi::backend::BindGroup,
    pub(super) slim: bool,
    /// The profile's cape (`PlayerSkin.cape`).
    pub(super) cape: Option<(rhi::backend::Texture, rhi::backend::BindGroup)>,
    /// The profile's own elytra (`PlayerSkin.elytra`).
    pub(super) elytra: Option<(rhi::backend::Texture, rhi::backend::BindGroup)>,
}

#[derive(Deserialize)]
pub(super) struct EquipmentClientInfoJson {
    #[serde(default)]
    pub(super) layers: HashMap<String, Vec<EquipmentLayerJson>>,
}

#[derive(Deserialize)]
pub(super) struct EquipmentLayerJson {
    pub(super) texture: String,
    #[serde(default)]
    pub(super) dyeable: Option<EquipmentDyeableJson>,
    /// Drawn with the wearer's elytra or cape texture when it has one
    /// (`EquipmentClientInfo.Layer.usePlayerTexture`).
    #[serde(default)]
    pub(super) use_player_texture: bool,
}

#[derive(Deserialize)]
pub(super) struct EquipmentDyeableJson {
    #[serde(default)]
    pub(super) color_when_undyed: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ArmorDye {
    None,
    Dyeable { color_when_undyed: Option<u32> },
}

pub(super) struct ArmorLayerDef {
    pub(super) texture_key: ResourceId,
    pub(super) dye: ArmorDye,
    pub(super) use_player_texture: bool,
}

#[derive(Default)]
pub(super) struct ArmorAssetDef {
    pub(super) humanoid: Vec<ArmorLayerDef>,
    pub(super) leggings: Vec<ArmorLayerDef>,
    pub(super) wings: Vec<ArmorLayerDef>,
    pub(super) llama_body: Vec<ArmorLayerDef>,
    pub(super) happy_ghast_body: Vec<ArmorLayerDef>,
    pub(super) strider_saddle: Vec<ArmorLayerDef>,
    /// The other mobs' saddle and body layers (`EXTRA_LAYER_TYPES`).
    pub(super) extra: HashMap<&'static str, Vec<ArmorLayerDef>>,
}

/// Saddles and body armour of mobs whose layer types have no field of
/// their own.
pub(super) const EXTRA_LAYER_TYPES: [&str; 12] = [
    "pig_saddle",
    "horse_saddle",
    "donkey_saddle",
    "mule_saddle",
    "skeleton_horse_saddle",
    "zombie_horse_saddle",
    "horse_body",
    "wolf_body",
    "camel_saddle",
    "camel_husk_saddle",
    "nautilus_saddle",
    "nautilus_body",
];

pub(super) struct ArmorTextureLayer {
    pub(super) texture: rhi::backend::Texture,
    pub(super) set: rhi::backend::BindGroup,
    pub(super) dye: ArmorDye,
    pub(super) use_player_texture: bool,
}

impl ArmorAsset {
    pub(super) fn layers_for(&self, slot: usize) -> &[ArmorTextureLayer] {
        if slot == LEGS_SLOT {
            &self.leggings
        } else {
            &self.humanoid
        }
    }
}

pub(super) fn armor_layer_tint(
    layer: &ArmorTextureLayer,
    armor: &ArmorRenderInfo,
) -> Option<[f32; 4]> {
    match layer.dye {
        ArmorDye::None => Some([1.0, 1.0, 1.0, 1.0]),
        ArmorDye::Dyeable { color_when_undyed } => {
            Some(rgb_tint(armor.dyed_color.or(color_when_undyed)?))
        }
    }
}

/// An opaque `0xRRGGBB` as an instance tint.
pub(super) fn rgb_tint(rgb: u32) -> [f32; 4] {
    [
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
        1.0,
    ]
}

#[derive(Default)]
pub(super) struct ArmorAsset {
    pub(super) humanoid: Vec<ArmorTextureLayer>,
    pub(super) leggings: Vec<ArmorTextureLayer>,
    pub(super) wings: Vec<ArmorTextureLayer>,
    pub(super) llama_body: Vec<ArmorTextureLayer>,
    pub(super) happy_ghast_body: Vec<ArmorTextureLayer>,
    pub(super) strider_saddle: Vec<ArmorTextureLayer>,
    pub(super) extra: HashMap<&'static str, Vec<ArmorTextureLayer>>,
}

impl ArmorAsset {
    pub(super) fn extra_layers(&self, layer_type: &str) -> &[ArmorTextureLayer] {
        self.extra.get(layer_type).map_or(&[], Vec::as_slice)
    }
}

pub(super) struct ArmorMesh {
    pub(super) model: BakedEntityModel,
    pub(super) vertex_buffer: rhi::backend::Buffer,
}

pub(super) struct ArmorMeshes {
    pub(super) humanoid: [ArmorMesh; 4],
    pub(super) husk: [ArmorMesh; 4],
    pub(super) wither_skeleton: [ArmorMesh; 4],
    pub(super) zombie_villager: [ArmorMesh; 4],
    pub(super) piglin: [ArmorMesh; 4],
    pub(super) armor_stand: [ArmorMesh; 4],
    pub(super) small_armor_stand: [ArmorMesh; 4],
    /// `LLAMA_DECOR` chestless and chested; the baby never shows a chest.
    pub(super) llama_decor: [ArmorMesh; 2],
    pub(super) baby_llama_decor: ArmorMesh,
    /// `HAPPY_GHAST_HARNESS` adult and baby.
    pub(super) happy_ghast_harness: [ArmorMesh; 2],
    /// `STRIDER_SADDLE`.
    pub(super) strider_saddle: ArmorMesh,
    /// `ELYTRA` and `ELYTRA_BABY`.
    pub(super) elytra: [ArmorMesh; 2],
    /// `PIG_SADDLE`.
    pub(super) pig_saddle: ArmorMesh,
    /// `HORSE_SADDLE`, `DONKEY_SADDLE`, `MULE_SADDLE` and the undead horses'
    /// (one mesh, unscaled), each unridden and ridden.
    pub(super) equine_saddles: [[ArmorMesh; 2]; 4],
    /// `HORSE_ARMOR`.
    pub(super) horse_armor: ArmorMesh,
    /// `WOLF_ARMOR`.
    pub(super) wolf_armor: ArmorMesh,
    /// `CAMEL_SADDLE` (also the husk's), unridden and ridden.
    pub(super) camel_saddle: [ArmorMesh; 2],
    /// `NAUTILUS_SADDLE`.
    pub(super) nautilus_saddle: ArmorMesh,
    /// `NAUTILUS_ARMOR`.
    pub(super) nautilus_armor: ArmorMesh,
    /// `PLAYER_CAPE`.
    pub(super) cape: ArmorMesh,
}

impl ArmorMeshes {
    /// Eternal: every mesh, for freeing. Destructured, so a mesh added to
    /// the struct and not here fails to compile: four were missed once and
    /// left five buffers at every exit.
    pub(super) fn all_mut(&mut self) -> Vec<&mut ArmorMesh> {
        let Self {
            humanoid,
            husk,
            wither_skeleton,
            zombie_villager,
            piglin,
            armor_stand,
            small_armor_stand,
            llama_decor,
            baby_llama_decor,
            happy_ghast_harness,
            strider_saddle,
            elytra,
            pig_saddle,
            equine_saddles,
            horse_armor,
            wolf_armor,
            camel_saddle,
            nautilus_saddle,
            nautilus_armor,
            cape,
        } = self;
        humanoid
            .iter_mut()
            .chain(husk)
            .chain(wither_skeleton)
            .chain(zombie_villager)
            .chain(piglin)
            .chain(armor_stand)
            .chain(small_armor_stand)
            .chain(llama_decor)
            .chain(happy_ghast_harness)
            .chain(elytra)
            .chain(equine_saddles.iter_mut().flatten())
            .chain(camel_saddle)
            .chain([
                baby_llama_decor,
                strider_saddle,
                pig_saddle,
                horse_armor,
                wolf_armor,
                nautilus_saddle,
                nautilus_armor,
                cape,
            ])
            .collect()
    }

    /// The saddle mesh and equipment layer type of a saddled mob
    /// (`SimpleEquipmentLayer`s with `EquipmentSlot.SADDLE`).
    pub(super) fn saddle_for(
        &self,
        kind: EntityKind,
        ridden: bool,
    ) -> Option<(&ArmorMesh, &'static str)> {
        let equine = |i: usize| &self.equine_saddles[i][ridden as usize];
        Some(match kind {
            EntityKind::Strider => (&self.strider_saddle, "strider_saddle"),
            EntityKind::Pig => (&self.pig_saddle, "pig_saddle"),
            EntityKind::Horse => (equine(0), "horse_saddle"),
            EntityKind::Donkey => (equine(1), "donkey_saddle"),
            EntityKind::Mule => (equine(2), "mule_saddle"),
            EntityKind::SkeletonHorse => (equine(3), "skeleton_horse_saddle"),
            EntityKind::ZombieHorse => (equine(3), "zombie_horse_saddle"),
            EntityKind::Camel => (&self.camel_saddle[ridden as usize], "camel_saddle"),
            EntityKind::CamelHusk => (&self.camel_saddle[ridden as usize], "camel_husk_saddle"),
            EntityKind::Nautilus | EntityKind::ZombieNautilus => {
                (&self.nautilus_saddle, "nautilus_saddle")
            }
            _ => return None,
        })
    }

    /// The body armour mesh and layer type (`HorseRenderer`'s
    /// `SimpleEquipmentLayer`, `WolfArmorLayer`).
    pub(super) fn body_armor_for(&self, kind: EntityKind) -> Option<(&ArmorMesh, &'static str)> {
        match kind {
            EntityKind::Horse => Some((&self.horse_armor, "horse_body")),
            EntityKind::Wolf => Some((&self.wolf_armor, "wolf_body")),
            EntityKind::Nautilus | EntityKind::ZombieNautilus => {
                Some((&self.nautilus_armor, "nautilus_body"))
            }
            _ => None,
        }
    }
}

impl MobEntry {
    pub(super) fn base_variant(&self, is_baby: bool, variant_index: u32) -> &MobVariant {
        let pool = if is_baby {
            self.baby_variants.as_ref().unwrap_or(&self.adult_variants)
        } else {
            &self.adult_variants
        };
        let idx = (variant_index as usize).min(pool.len().saturating_sub(1));
        &pool[idx]
    }

    pub(super) fn overlays(&self, is_baby: bool) -> &[Vec<MobVariant>] {
        if is_baby {
            &self.baby_overlays
        } else {
            &self.adult_overlays
        }
    }

    pub(super) fn overlay_variant(
        &self,
        is_baby: bool,
        slot: usize,
        variant_index: u32,
    ) -> &MobVariant {
        let pool = &self.overlays(is_baby)[slot];
        let idx = (variant_index as usize).min(pool.len().saturating_sub(1));
        &pool[idx]
    }
}

pub const WHITE_TINT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

/// Pool length the `*_VARIANT_ORDER` slice implies for mobs whose variant
/// index comes from a synced registry.
pub(super) fn expected_variant_count(kind: EntityKind) -> Option<usize> {
    match kind {
        EntityKind::Chicken => Some(CHICKEN_VARIANT_ORDER.len()),
        EntityKind::Cow => Some(COW_VARIANT_ORDER.len()),
        EntityKind::Wolf => Some(WOLF_VARIANT_ORDER.len() * 3),
        EntityKind::Cat => Some(CAT_VARIANT_ORDER.len()),
        EntityKind::Frog => Some(crate::entity::variants::FROG_VARIANT_ORDER.len()),
        EntityKind::ZombieNautilus => {
            Some(crate::entity::variants::ZOMBIE_NAUTILUS_VARIANT_ORDER.len())
        }
        _ => None,
    }
}

/// Vanilla `OverlayTexture` hurt pixel (ARGB 0xB2FF0000): rgb is the overlay
/// color, `a` is how much of the base color survives the mix.
pub(super) const HURT_OVERLAY: [f32; 4] = [1.0, 0.0, 0.0, 178.0 / 255.0];
pub const NO_OVERLAY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
pub const ENTITY_ALPHA_CUTOFF: f32 = 0.5;
pub const ARMOR_ALPHA_CUTOFF: f32 = 0.1;

pub const WOOL_COLOR_RGBA: [[f32; 4]; 16] = [
    rgb(0xF0F0F0), // 0 white
    rgb(0xEB8844), // 1 orange
    rgb(0xC354CD), // 2 magenta
    rgb(0x6689D3), // 3 light_blue
    rgb(0xDECF2A), // 4 yellow
    rgb(0x41CD34), // 5 lime
    rgb(0xD88198), // 6 pink
    rgb(0x434343), // 7 gray
    rgb(0xABABAB), // 8 light_gray
    rgb(0x287697), // 9 cyan
    rgb(0x7B2FBE), // 10 purple
    rgb(0x253192), // 11 blue
    rgb(0x51301A), // 12 brown
    rgb(0x3B511A), // 13 green
    rgb(0xB3312C), // 14 red
    rgb(0x1E1B1B), // 15 black
];

pub(super) const fn rgb(hex: u32) -> [f32; 4] {
    let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
    let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
    let b = (hex & 0xFF) as f32 / 255.0;
    [r, g, b, 1.0]
}

pub fn wool_color_tint(color: u8) -> [f32; 4] {
    WOOL_COLOR_RGBA[(color & 0x0F) as usize]
}

// Eternal: in eternal-world beside the dye names (2026-12-15 crate split).
pub use eternal_world::block::entity_kinds::dye_color_tint;

pub fn jeb_sheep_tint(entity_id: i32, age_in_ticks: u32) -> [f32; 4] {
    let base = (age_in_ticks / 25).wrapping_add(entity_id as u32);
    let c1 = (base % 16) as usize;
    let c2 = ((base + 1) % 16) as usize;
    let t = (age_in_ticks % 25) as f32 / 25.0;
    let a = WOOL_COLOR_RGBA[c1];
    let b = WOOL_COLOR_RGBA[c2];
    [
        a[0] * (1.0 - t) + b[0] * t,
        a[1] * (1.0 - t) + b[1] * t,
        a[2] * (1.0 - t) + b[2] * t,
        1.0,
    ]
}

pub(super) fn equipment_texture_key(texture: &str, layer_type: &str) -> Option<ResourceId> {
    let (namespace, path) = texture.split_once(':').unwrap_or(("minecraft", texture));
    let path = format!("textures/entity/equipment/{layer_type}/{path}.png");
    ResourceId::from_parts(namespace, &path).ok()
}

pub(super) fn discover_equipment_json(
    resources: &dyn ResourceManager,
) -> HashMap<String, ResourceContent> {
    let entries = match resources.list_resources("equipment", &|id| id.path().ends_with(".json")) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!("Failed to list equipment definitions: {error}");
            return HashMap::new();
        }
    };
    entries
        .into_iter()
        .filter_map(|(id, resource)| {
            let path = id
                .path()
                .strip_prefix("equipment/")?
                .strip_suffix(".json")?;
            Some((
                format!("{}:{path}", id.namespace()),
                resource.content().clone(),
            ))
        })
        .collect()
}

pub(super) fn read_equipment_json(content: &ResourceContent) -> Option<EquipmentClientInfoJson> {
    serde_json::from_reader(content.open().ok()?)
        .map_err(|error| {
            tracing::warn!(
                "Failed to parse equipment definition {}: {error}",
                content.id()
            );
            error
        })
        .ok()
}

pub(super) fn armor_layer_defs(
    layers: &[EquipmentLayerJson],
    layer_type: &str,
) -> Vec<ArmorLayerDef> {
    layers
        .iter()
        .filter_map(|layer| {
            let texture_key = equipment_texture_key(&layer.texture, layer_type)?;
            let dye = layer
                .dyeable
                .as_ref()
                .map_or(ArmorDye::None, |dyeable| ArmorDye::Dyeable {
                    color_when_undyed: dyeable
                        .color_when_undyed
                        .map(|color| color as u32 & 0x00ff_ffff),
                });
            Some(ArmorLayerDef {
                texture_key,
                dye,
                use_player_texture: layer.use_player_texture,
            })
        })
        .collect()
}

pub(super) fn load_armor_asset_defs(
    resources: &dyn ResourceManager,
) -> HashMap<String, ArmorAssetDef> {
    let mut defs = load_vanilla_armor_asset_defs(resources);
    // Eternal: custom item texture rules' armor and elytra assets, which keep
    // the item's own layers where the rule has none.
    let specs = eternal_game::world::block::cit::load_armor(resources, |kind| {
        pomme_item::defaults::component::<Equippable>(kind)
            .and_then(|e| e.asset_id)
            .map(|id| id.to_string())
    });
    for spec in specs {
        let layers = |textures: Vec<ResourceId>,
                      base: fn(&ArmorAssetDef) -> &Vec<ArmorLayerDef>| {
            if textures.is_empty() {
                return spec
                    .base
                    .as_ref()
                    .and_then(|b| defs.get(b))
                    .map(|def| {
                        base(def)
                            .iter()
                            .map(|l| ArmorLayerDef {
                                texture_key: l.texture_key.clone(),
                                dye: l.dye,
                                use_player_texture: l.use_player_texture,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            textures
                .into_iter()
                // A rule's own elytra texture replaces the cape, so it
                // doesn't take the wearer's.
                .map(|texture_key| ArmorLayerDef {
                    texture_key,
                    dye: ArmorDye::None,
                    use_player_texture: false,
                })
                .collect::<Vec<_>>()
        };
        let asset = ArmorAssetDef {
            humanoid: layers(spec.humanoid.clone(), |d| &d.humanoid),
            leggings: layers(spec.leggings.clone(), |d| &d.leggings),
            wings: layers(spec.wings.clone(), |d| &d.wings),
            ..Default::default()
        };
        defs.insert(spec.id.clone(), asset);
    }
    defs
}

pub(super) fn load_vanilla_armor_asset_defs(
    resources: &dyn ResourceManager,
) -> HashMap<String, ArmorAssetDef> {
    discover_equipment_json(resources)
        .into_iter()
        .filter_map(|(id, path)| {
            let info = read_equipment_json(&path)?;
            let layers = |ty| {
                info.layers
                    .get(ty)
                    .map_or_else(Vec::new, |layers| armor_layer_defs(layers, ty))
            };
            let humanoid = layers("humanoid");
            let leggings = layers("humanoid_leggings");
            let wings = layers("wings");
            let llama_body = layers("llama_body");
            let happy_ghast_body = layers("happy_ghast_body");
            let strider_saddle = layers("strider_saddle");
            let extra: HashMap<&'static str, Vec<ArmorLayerDef>> = EXTRA_LAYER_TYPES
                .into_iter()
                .map(|ty| (ty, layers(ty)))
                .filter(|(_, layers)| !layers.is_empty())
                .collect();
            (!humanoid.is_empty()
                || !extra.is_empty()
                || !leggings.is_empty()
                || !wings.is_empty()
                || !llama_body.is_empty()
                || !happy_ghast_body.is_empty()
                || !strider_saddle.is_empty())
            .then_some((
                id,
                ArmorAssetDef {
                    humanoid,
                    leggings,
                    wings,
                    llama_body,
                    happy_ghast_body,
                    strider_saddle,
                    extra,
                },
            ))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_armor_texture_layer(
    device: &rhi::backend::Device,
    texture_layout: rhi::backend::BindGroupLayout,
    texture_sampler: rhi::backend::Sampler,
    resources: &dyn ResourceManager,
    def: ArmorLayerDef,
) -> ArmorTextureLayer {
    let resource = resources.get_resource(&def.texture_key).ok().flatten();
    let (pixels, width, height) = resource
        .and_then(|r| util::load_resource_png(r.content()))
        .unwrap_or_else(|| {
            tracing::warn!(
                "Failed to load equipment texture {}, using fallback",
                def.texture_key
            );
            fallback_texture(64)
        });
    let texture = util::create_sampled_texture(device, "armor_texture", &pixels, width, height);

    let set = util::create_texture_group(device, texture_layout, texture.handle(), texture_sampler);

    ArmorTextureLayer {
        texture,
        set,
        dye: def.dye,
        use_player_texture: def.use_player_texture,
    }
}

/// Loads every equipment definition with humanoid or llama layers and
/// uploads its textures.
pub(super) fn load_armor_assets(
    device: &rhi::backend::Device,
    texture_layout: rhi::backend::BindGroupLayout,
    texture_sampler: rhi::backend::Sampler,
    resources: &dyn ResourceManager,
) -> HashMap<String, ArmorAsset> {
    let defs = load_armor_asset_defs(resources);
    defs.into_iter()
        .map(|(id, def)| {
            let build = |layer| {
                build_armor_texture_layer(device, texture_layout, texture_sampler, resources, layer)
            };
            (
                id,
                ArmorAsset {
                    humanoid: def.humanoid.into_iter().map(build).collect(),
                    leggings: def.leggings.into_iter().map(build).collect(),
                    wings: def.wings.into_iter().map(build).collect(),
                    llama_body: def.llama_body.into_iter().map(build).collect(),
                    happy_ghast_body: def.happy_ghast_body.into_iter().map(build).collect(),
                    strider_saddle: def.strider_saddle.into_iter().map(build).collect(),
                    extra: def
                        .extra
                        .into_iter()
                        .map(|(ty, layers)| (ty, layers.into_iter().map(build).collect()))
                        .collect(),
                },
            )
        })
        .collect()
}

pub(super) fn build_armor_mesh(
    device: &rhi::backend::Device,
    model: BakedEntityModel,
) -> ArmorMesh {
    let vertex_buffer = rhi::backend::Buffer::with_data(
        device,
        "armor_vertices",
        bytemuck::cast_slice(&model.vertices),
        rhi::BufferUsages::VERTEX,
    );
    ArmorMesh {
        model,
        vertex_buffer,
    }
}

pub(super) fn build_armor_meshes(device: &rhi::backend::Device) -> ArmorMeshes {
    let bake = |bake_slot: fn(entity_model::HumanoidArmorSlot) -> BakedEntityModel| {
        entity_model::HumanoidArmorSlot::ALL.map(|slot| build_armor_mesh(device, bake_slot(slot)))
    };
    ArmorMeshes {
        humanoid: bake(entity_model::bake_humanoid_armor_model),
        husk: bake(entity_model::bake_husk_armor_model),
        wither_skeleton: bake(entity_model::bake_wither_skeleton_armor_model),
        zombie_villager: bake(entity_model::bake_zombie_villager_armor_model),
        piglin: bake(entity_model::bake_piglin_armor_model),
        armor_stand: bake(entity_model::bake_armor_stand_armor_model),
        small_armor_stand: bake(entity_model::bake_small_armor_stand_armor_model),
        llama_decor: [false, true]
            .map(|chest| build_armor_mesh(device, entity_model::bake_llama_decor_model(chest))),
        baby_llama_decor: build_armor_mesh(device, entity_model::bake_baby_llama_decor_model()),
        happy_ghast_harness: [false, true].map(|baby| {
            build_armor_mesh(device, entity_model::bake_happy_ghast_harness_model(baby))
        }),
        strider_saddle: build_armor_mesh(device, entity_model::bake_strider_model()),
        elytra: [false, true]
            .map(|baby| build_armor_mesh(device, entity_model::bake_elytra_model(baby))),
        pig_saddle: build_armor_mesh(device, entity_model::bake_pig_saddle_model()),
        equine_saddles: [(1.1, false), (0.87, true), (0.92, true), (1.0, false)].map(
            |(scale, donkey)| {
                [false, true].map(|ridden| {
                    build_armor_mesh(
                        device,
                        entity_model::bake_equine_saddle_model(scale, donkey, ridden),
                    )
                })
            },
        ),
        horse_armor: build_armor_mesh(device, entity_model::bake_horse_armor_model()),
        wolf_armor: build_armor_mesh(device, entity_model::bake_wolf_armor_model()),
        camel_saddle: [false, true]
            .map(|ridden| build_armor_mesh(device, entity_model::bake_camel_saddle_model(ridden))),
        nautilus_saddle: build_armor_mesh(device, entity_model::bake_nautilus_saddle_model()),
        nautilus_armor: build_armor_mesh(device, entity_model::bake_nautilus_armor_model()),
        cape: build_armor_mesh(device, entity_model::bake_player_cape_model()),
    }
}

pub(super) fn destroy_armor_assets(
    device: &rhi::backend::Device,
    assets: &mut HashMap<String, ArmorAsset>,
) {
    for layer in assets.drain().flat_map(|(_, asset)| {
        asset
            .humanoid
            .into_iter()
            .chain(asset.leggings)
            .chain(asset.wings)
            .chain(asset.llama_body)
            .chain(asset.happy_ghast_body)
            .chain(asset.strider_saddle)
            .chain(asset.extra.into_values().flatten())
    }) {
        layer.texture.destroy(device);
        layer.set.destroy(device);
    }
}

impl ArmorMeshes {
    // TODO: the other vanilla `HumanoidArmorLayer` wearers once pomme renders
    // them: parched, giant.
    pub(super) fn for_entity(
        &self,
        kind: EntityKind,
        is_baby: bool,
        slot: usize,
    ) -> Option<&ArmorMesh> {
        if slot >= 4 {
            return None;
        }
        match kind {
            EntityKind::ArmorStand if is_baby => Some(&self.small_armor_stand[slot]),
            EntityKind::ArmorStand => Some(&self.armor_stand[slot]),
            // TODO: baby armor: the `HUMANOID_BABY` equipment layer type and
            // `HumanoidModel.createBabyArmorMeshSet`. The baby zombies' sets
            // need anisotropic `CubeDeformation`, which pomme's model format
            // lacks; the baby piglins' (`AbstractPiglinModel`, a uniform 0.7)
            // don't.
            _ if is_baby => None,
            EntityKind::ZombieVillager => Some(&self.zombie_villager[slot]),
            EntityKind::Husk => Some(&self.husk[slot]),
            EntityKind::WitherSkeleton => Some(&self.wither_skeleton[slot]),
            EntityKind::Piglin | EntityKind::PiglinBrute | EntityKind::ZombifiedPiglin => {
                Some(&self.piglin[slot])
            }
            EntityKind::Player
            | EntityKind::Zombie
            | EntityKind::Drowned
            | EntityKind::Skeleton
            | EntityKind::Stray
            | EntityKind::Bogged => Some(&self.humanoid[slot]),
            _ => None,
        }
    }
}
