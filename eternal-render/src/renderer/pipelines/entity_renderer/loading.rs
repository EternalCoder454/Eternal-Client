//! Culling boxes, variant building, texture loading and pipeline creation.

#[allow(unused_imports)]
use super::*;

pub(super) const ANIM_MARGIN: f32 = 0.5;
/// Vanilla `AvatarRenderer.scale`: players render at 15/16 model scale.
pub(super) const PLAYER_MODEL_SCALE: f32 = 0.9375;

/// Bounding-sphere frustum + distance cull. The frustum planes operate on
/// camera-relative coords (like chunk cull), so the entity position is
/// rebased against the eye in f64 first.
/// Eternal: the world box occlusion culling tests, the hitbox grown by half
/// a block for limbs and animation (Entity Culling pads the same way).
pub fn culling_box(info: &EntityRenderInfo) -> (glam::DVec3, glam::DVec3) {
    let (w, h) = entity_bounds(info.entity_kind, info.is_baby);
    let half = 0.5 * f64::from(w) + 0.5;
    let p = *info.position;
    (
        glam::dvec3(p.x - half, p.y - 0.5, p.z - half),
        glam::dvec3(p.x + half, p.y + f64::from(h) + 0.5, p.z + half),
    )
}

/// The untransformed culling sphere of a `kind`: its radius, and its
/// center's height above the entity's feet.
fn cull_sphere(kind: EntityKind, is_baby: bool, stand_anim: f32) -> (f32, f32) {
    let (w, mut h) = entity_bounds(kind, is_baby);
    // A standing polar bear's hitbox stretches up to double height.
    if kind == EntityKind::PolarBear {
        h *= 1.0 + stand_anim;
    }
    // Renderer `getBoundingBoxForCulling().inflate(..)` overrides grow the
    // box on every side around the same center (the sniffer's head reaches
    // well past its hitbox).
    let inflate = match kind {
        EntityKind::Sniffer => 0.6,
        _ => 0.0,
    };
    // `HappyGhastRenderer.getBoundingBoxForCulling` drops the box's floor by
    // half its height.
    let drop = if kind == EntityKind::HappyGhast {
        h * 0.5
    } else {
        0.0
    };
    let (cw, ch) = (w + 2.0 * inflate, h + drop + 2.0 * inflate);
    (
        0.5 * (2.0 * cw * cw + ch * ch).sqrt() + ANIM_MARGIN,
        (h - drop) * 0.5,
    )
}

/// Eternal: [`cull_sphere`] of every kind, adult then baby, by kind id. The
/// cull runs for each entity several times a frame (pose, draw, held items),
/// and the size lookups and square root were most of its cost; only a polar
/// bear's sphere changes as it stands up.
fn cached_cull_sphere(kind: EntityKind, is_baby: bool) -> (f32, f32) {
    static TABLE: std::sync::OnceLock<Box<[(f32, f32)]>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        EntityKind::ALL
            .iter()
            .flat_map(|&kind| [false, true].map(|is_baby| cull_sphere(kind, is_baby, 0.0)))
            .collect()
    });
    table[kind as usize * 2 + usize::from(is_baby)]
}

pub(super) fn entity_visible(
    info: &EntityRenderInfo,
    frustum: &[[f32; 4]; 6],
    eye: glam::DVec3,
    cull_dist: f32,
) -> bool {
    let (base_radius, lift) = if info.entity_kind == EntityKind::PolarBear {
        cull_sphere(info.entity_kind, info.is_baby, info.stand_anim())
    } else {
        cached_cull_sphere(info.entity_kind, info.is_baby)
    };
    // A body transform (slime size/squish) can grow the entity well past its
    // base bounds: scale the sphere and its center by the largest axis scale,
    // and pad the radius by the translation (pure-rotation transforms still
    // displace pivots — squid pitch, cat lie-down).
    let (scale, shift) = info.body_transform().map_or((1.0, 0.0), |m| {
        let s = m
            .x_axis
            .length_squared()
            .max(m.y_axis.length_squared())
            .max(m.z_axis.length_squared())
            .sqrt()
            .max(1.0);
        (s, m.w_axis.truncate().length())
    });
    let radius = base_radius * scale + shift;
    let mut q = (*info.position - eye).as_vec3();
    q.y += lift * scale;
    // Distance-cull with the radius as margin so an oversized entity stays
    // visible while any of its body is in range.
    let max_dist = cull_dist + radius;
    if q.length_squared() > max_dist * max_dist {
        return false;
    }
    for pl in frustum {
        if pl[0] * q.x + pl[1] * q.y + pl[2] * q.z + pl[3] < -radius {
            return false;
        }
    }
    true
}

/// Anim part-name indices are computed against the base variant's model and
/// reused for each overlay draw, so overlay part order must match the base
/// (asserted at construction rather than rendering wrong limbs). Overlays
/// whose part poses also match share the base's transforms; the rest are
/// flagged `own_pivots` and get their own.
pub(super) fn link_overlays(base: &[MobVariant], overlays: &mut [Vec<MobVariant>]) {
    let Some(base_first) = base.first() else {
        return;
    };
    let base_names: Vec<&str> = base_first
        .mesh
        .model
        .parts
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    for overlay in overlays.iter_mut().flatten() {
        let overlay_names: Vec<&str> = overlay
            .mesh
            .model
            .parts
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(
            base_names, overlay_names,
            "overlay part order must match base; anim indices are shared across both"
        );
        overlay.own_pivots = !base_first.mesh.model.same_part_poses(&overlay.mesh.model);
    }
}

// TODO: batch the per-texture one-time upload submits into one fence wait.
/// The variants of one texture list, all on one mesh from `meshes` (Eternal:
/// a zombie villager's 33 layer textures draw 2 meshes, once uploaded each).
#[allow(clippy::too_many_arguments)]
pub(super) fn build_variants(
    device: &rhi::backend::Device,
    texture_layout: rhi::backend::BindGroupLayout,
    texture_sampler: rhi::backend::Sampler,
    texture_sampler_repeat: rhi::backend::Sampler,
    resources: &dyn ResourceManager,
    meshes: &mut MeshCache,
    variant: VariantDef,
) -> Vec<MobVariant> {
    let VariantDef {
        model,
        tex_variants,
        tex_size,
        overlay_kind,
        invisible_outline,
    } = variant;
    // The scrolling swirl needs REPEAT wrapping; everything else clamps.
    let sampler = match overlay_kind {
        OverlayKind::SwirlAdditive => texture_sampler_repeat,
        _ => texture_sampler,
    };
    let mesh = meshes.get(device, model);

    tex_variants
        .iter()
        .map(|tex_keys| {
            let texture = load_entity_texture(device, resources, tex_keys, tex_size);
            let pbr = load_entity_pbr(device, resources, tex_keys);

            let texture_set =
                util::create_texture_group(device, texture_layout, texture.handle(), sampler);

            MobVariant {
                texture_keys: tex_keys,
                fallback_size: tex_size,
                mesh: Arc::clone(&mesh),
                texture,
                texture_set,
                pbr,
                overlay_kind,
                invisible_outline,
                own_pivots: false,
                etf: None,
                cem: None,
                cem_anim: None,
            }
        })
        .collect()
}

pub fn load_entity_texture(
    device: &rhi::backend::Device,
    resources: &dyn ResourceManager,
    asset_keys: &[ResourceId],
    fallback_size: u32,
) -> rhi::backend::Texture {
    let mut loaded_key = None;
    let (pixels, width, height) = asset_keys
        .iter()
        .find_map(|key| {
            let png = util::load_asset_png(resources, key)?;
            loaded_key = Some(key);
            Some(png)
        })
        .unwrap_or_else(|| {
            tracing::warn!(
                "Failed to load entity texture {:?}, using fallback",
                asset_keys
            );
            fallback_texture(fallback_size)
        });

    let texture = util::create_sampled_texture(device, "entity_texture", &pixels, width, height);
    // Eternal: a pack's custom animation of this texture.
    if let Some(key) = loaded_key {
        eternal_terrain::custom_anim::attach(device, key, &texture, width, height);
    }
    texture
}

/// Eternal: the LabPBR maps beside the entity texture `asset_keys` resolve
/// to, `<texture>_n.png` and `<texture>_s.png`, as Iris reads them; `None`
/// when the resource packs have neither. A missing one reads flat (normal)
/// or zero (specular).
pub fn load_entity_pbr(
    device: &rhi::backend::Device,
    resources: &dyn ResourceManager,
    asset_keys: &[ResourceId],
) -> Option<[rhi::backend::Texture; 2]> {
    let key = asset_keys
        .iter()
        .find(|key| util::load_asset_png(resources, key).is_some())?;
    let stem = key.path().strip_suffix(".png")?;
    let map = |suffix: &str| {
        let id = ResourceId::from_parts(key.namespace(), &format!("{stem}{suffix}.png")).ok()?;
        util::load_asset_png(resources, &id)
    };
    let (normal, specular) = (map("_n"), map("_s"));
    if normal.is_none() && specular.is_none() {
        return None;
    }
    let texture = |label, png: Option<(Vec<u8>, u32, u32)>, flat: [u8; 4]| {
        let (pixels, width, height) = png.unwrap_or_else(|| (flat.to_vec(), 1, 1));
        util::create_sampled_texture(device, label, &pixels, width, height)
    };
    Some([
        texture("entity_normal", normal, [128, 128, 255, 255]),
        texture("entity_specular", specular, [0, 0, 0, 0]),
    ])
}

/// Frees a skin at shutdown, after the device has gone idle. A skin replaced,
/// removed or cleared while frames are in flight goes through
/// `util::Retired` instead (`setup.rs`), freed once those frames finish.
pub(super) fn free_player_skin_texture(device: &rhi::backend::Device, skin: PlayerSkinTexture) {
    skin.texture.destroy(device);
    skin.set.destroy(device);
    for (texture, set) in skin.cape.into_iter().chain(skin.elytra) {
        texture.destroy(device);
        set.destroy(device);
    }
}

pub fn fallback_texture(size: u32) -> (Vec<u8>, u32, u32) {
    let pixels = [219u8, 148, 148, 255].repeat((size * size) as usize);
    (pixels, size, size)
}

/// The entity render pipelines, in draw order: opaque base, translucent eyes,
/// additive swirl.
pub(super) fn create_pipelines(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> [rhi::backend::RenderPipeline; 7] {
    [
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::TranslucentCulled,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::Opaque,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::OpaqueCulled,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::TranslucentDepthWrite,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::Translucent,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::Additive,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::WaterMask,
            ModelInput::Instanced,
        ),
    ]
}

/// Binding 0: per-vertex mesh data. Instanced pipelines add binding 1 with
/// per-instance data (the model matrix's top three rows, tint, overlay, uv),
/// one `EntityInstance` per (entity, part), at locations 3 to 8;
/// push-constant ones bind only the mesh.
pub const INSTANCED_BUFFERS: [rhi::VertexBufferLayout<'static>; 2] = [
    EntityVertex::BUFFER,
    rhi::VertexBufferLayout {
        stride: size_of::<EntityInstance>() as u32,
        step_mode: rhi::VertexStepMode::Instance,
        attributes: &rhi::packed_attributes(
            3,
            [
                VertexFormat::Float32x4,
                VertexFormat::Float32x4,
                VertexFormat::Float32x4,
                VertexFormat::Float16x4,
                VertexFormat::Unorm8x4,
                VertexFormat::Float32x4,
            ],
        ),
    },
];

/// Vanilla's `OUTLINE_NO_CULL` / `OUTLINE_CULL`: the instanced model drawn flat
/// in its outline colour into the outline target, with no depth or blend.
pub(super) fn create_outline_pipeline(
    device: &rhi::backend::Device,
    layout: rhi::backend::PipelineLayout,
    cull_mode: rhi::CullMode,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        crate::renderer::pipelines::post::targets(),
        layout,
        &rhi::RenderPipelineDesc {
            cull_mode,
            ..rhi::RenderPipelineDesc::new(
                "entity outline",
                shader::include_shader!("entity.vert"),
                shader::include_shader!("entity_outline.frag"),
                &INSTANCED_BUFFERS,
            )
        },
    )
}

/// Source of a draw's model matrix: mobs are GPU-instanced (binding 1, a perf
/// divergence from vanilla); block entities keep vanilla's per-draw
/// push-constant transform (binding 0 only).
pub enum ModelInput {
    Instanced,
    PushConstant,
}

/// The energy swirl's glow.
// TODO: vanilla `ENERGY_SWIRL` is `BlendFunction.ADDITIVE`, one and one.
pub const SWIRL_BLEND: rhi::BlendState = rhi::BlendState {
    color: rhi::BlendComponent {
        src: rhi::BlendFactor::SrcAlpha,
        dst: rhi::BlendFactor::One,
    },
    alpha: rhi::BlendComponent {
        src: rhi::BlendFactor::One,
        dst: rhi::BlendFactor::One,
    },
};

pub fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    blend: BlendMode,
    model_input: ModelInput,
) -> rhi::backend::RenderPipeline {
    let vertex_shader: rhi::Shader = match model_input {
        ModelInput::Instanced => shader::include_shader!("entity.vert"),
        ModelInput::PushConstant => shader::include_shader!("block_entity.vert"),
    };
    let vertex_buffers = match model_input {
        ModelInput::Instanced => &INSTANCED_BUFFERS[..],
        ModelInput::PushConstant => &INSTANCED_BUFFERS[..1],
    };
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            write_color: blend != BlendMode::WaterMask,
            cull_mode: if matches!(
                blend,
                BlendMode::OpaqueCulled | BlendMode::TranslucentCulled | BlendMode::WaterMask
            ) {
                rhi::CullMode::Back
            } else {
                rhi::CullMode::None
            },
            // Only the translucent eyes overlay skips depth-write (vanilla
            // `EYES`); the opaque base, slime shell, and additive swirl write
            // depth.
            depth: Some(if blend == BlendMode::Translucent {
                rhi::DepthState::READ_ONLY
            } else {
                rhi::DepthState::WRITE
            }),
            blend: match blend {
                BlendMode::Opaque | BlendMode::OpaqueCulled | BlendMode::WaterMask => None,
                // Glowing eyes, slime shell.
                BlendMode::Translucent
                | BlendMode::TranslucentDepthWrite
                | BlendMode::TranslucentCulled => Some(rhi::BlendState::TRANSLUCENT),
                BlendMode::Additive => Some(SWIRL_BLEND),
            },
            ..rhi::RenderPipelineDesc::new(
                "entity",
                vertex_shader,
                shader::include_shader!("entity.frag"),
                vertex_buffers,
            )
        },
    )
}

/// Eternal: the part transforms of a wearer's equipment, computed once per
/// skeleton. `compute_part_transforms` reads only a model's skeleton (part
/// order, pivots, rest rotations, parents, scales) and the anim, and the
/// anims read only the skeleton too, so models whose skeletons match
/// (`same_part_poses`) pose alike: a piece on the wearer's own skeleton takes
/// the wearer's transforms, and pieces sharing another skeleton share one
/// set.
#[derive(Default)]
pub(super) struct WornPoses<'m> {
    /// Transform sets, kept between wearers for their allocations.
    pub(super) sets: Vec<(Option<&'m BakedEntityModel>, Vec<glam::Mat4>)>,
    /// How many of `sets` belong to this wearer.
    pub(super) used: usize,
    /// `same_part_poses` answers, by model pair.
    pub(super) same: Vec<(*const BakedEntityModel, *const BakedEntityModel, bool)>,
    /// Eternal: `part_map_onto` answers, by (piece, wearer) model pair.
    pub(super) maps: Vec<(
        *const BakedEntityModel,
        *const BakedEntityModel,
        Option<Vec<usize>>,
    )>,
}

/// Eternal: where [`WornPoses::fit`] found a piece's part transforms.
enum Fit {
    /// The wearer's own, [`VisEntity::part_transforms`].
    Wearer,
    /// The wearer's, picked part by part by `maps[i]`'s map.
    Mapped(usize),
    /// Posed into `sets[i]`.
    Set(usize),
}

impl<'m> WornPoses<'m> {
    pub(super) fn next_wearer(&mut self) {
        self.used = 0;
    }

    pub(super) fn same(
        same: &mut Vec<(*const BakedEntityModel, *const BakedEntityModel, bool)>,
        a: &BakedEntityModel,
        b: &BakedEntityModel,
    ) -> bool {
        let key = (a as *const _, b as *const _);
        if std::ptr::eq(a, b) {
            return true;
        }
        if let Some(&(_, _, answer)) = same.iter().find(|s| (s.0, s.1) == key) {
            return answer;
        }
        let answer = a.same_part_poses(b);
        same.push((key.0, key.1, answer));
        answer
    }

    /// The next of `sets` for this wearer, kept from an earlier one for its
    /// allocation.
    fn next_set(&mut self) -> usize {
        if self.used == self.sets.len() {
            self.sets.push((None, Vec::new()));
        }
        self.used += 1;
        self.used - 1
    }

    pub(super) fn pose<'v>(
        &'v mut self,
        v: &'v VisEntity<'_>,
        model: &'m BakedEntityModel,
        anim: impl FnOnce(&BakedEntityModel) -> entity_model::PartAnim,
    ) -> &'v [glam::Mat4] {
        match self.fit(v, model, anim) {
            Fit::Wearer => &v.part_transforms,
            Fit::Mapped(mi) => {
                let i = self.next_set();
                let (posed, transforms) = &mut self.sets[i];
                *posed = None;
                transforms.clear();
                let map = self.maps[mi].2.as_deref().unwrap_or_default();
                transforms.extend(map.iter().map(|&w| v.part_transforms[w]));
                &self.sets[i].1
            }
            Fit::Set(i) => &self.sets[i].1,
        }
    }

    /// Eternal: [`Self::pose`]'s transforms, each after the wearer's
    /// `entity_mat`, added to `out`. A piece that takes its wearer's parts
    /// reads them in place, where they were copied out and then copied again
    /// multiplied (a crowd in armour spent a tenth of its frame here).
    pub(super) fn pose_into(
        &mut self,
        v: &VisEntity<'_>,
        model: &'m BakedEntityModel,
        anim: impl FnOnce(&BakedEntityModel) -> entity_model::PartAnim,
        out: &mut Vec<glam::Mat4>,
    ) {
        let entity = v.entity_mat;
        match self.fit(v, model, anim) {
            Fit::Wearer => out.extend(v.part_transforms.iter().map(|part| entity * *part)),
            Fit::Mapped(mi) => {
                let map = self.maps[mi].2.as_deref().unwrap_or_default();
                out.extend(map.iter().map(|&w| entity * v.part_transforms[w]));
            }
            Fit::Set(i) => out.extend(self.sets[i].1.iter().map(|part| entity * *part)),
        }
    }

    /// Where `model`'s part transforms on `v` come from, posing them into a
    /// set when they're the piece's own.
    fn fit(
        &mut self,
        v: &VisEntity<'_>,
        model: &'m BakedEntityModel,
        anim: impl FnOnce(&BakedEntityModel) -> entity_model::PartAnim,
    ) -> Fit {
        if Self::same(&mut self.same, model, v.model) {
            return Fit::Wearer;
        }
        // Eternal: on a resource pack's model, the piece takes its animated
        // parts' transforms; `anim` poses only the parts the pack's model
        // doesn't have (a helmet's hat layer).
        if v.follows_pack {
            let rest = anim(model);
            let i = self.next_set();
            let (posed, transforms) = &mut self.sets[i];
            *posed = None;
            if !model.follow_transforms_into(v.model, &v.part_transforms, &rest, transforms) {
                model.compute_part_transforms_into(&rest, transforms);
            }
            return Fit::Set(i);
        }
        // Eternal: a piece whose parts are a same-posed subset of the
        // wearer's (armour on a player, whose skeleton adds the outer
        // layer) takes those parts' transforms instead of posing again.
        let key = (
            model as *const BakedEntityModel,
            v.model as *const BakedEntityModel,
        );
        let mi = match self.maps.iter().position(|m| (m.0, m.1) == key) {
            Some(mi) => mi,
            None => {
                self.maps.push((key.0, key.1, model.part_map_onto(v.model)));
                self.maps.len() - 1
            }
        };
        if let Some(map) = &self.maps[mi].2
            && map.iter().all(|&i| i < v.part_transforms.len())
        {
            // Debug builds (the in-game tests) check the shortcut against
            // posing the piece itself.
            #[cfg(debug_assertions)]
            {
                let fresh = model.compute_part_transforms(&anim(model));
                let off = fresh
                    .iter()
                    .zip(map.iter().map(|&w| v.part_transforms[w]))
                    .map(|(a, b)| {
                        (*a - b)
                            .to_cols_array()
                            .iter()
                            .map(|x| x.abs())
                            .fold(0.0f32, f32::max)
                    })
                    .fold(0.0f32, f32::max);
                if off > 1e-3 {
                    tracing::warn!(off, "worn piece posed unlike its wearer's parts");
                }
            }
            return Fit::Mapped(mi);
        }
        let (sets, same) = (&mut self.sets, &mut self.same);
        let found = sets[..self.used]
            .iter()
            .position(|(posed, _)| posed.is_some_and(|posed| Self::same(same, posed, model)));
        match found {
            Some(i) => Fit::Set(i),
            None => {
                let i = self.next_set();
                let (posed, transforms) = &mut self.sets[i];
                *posed = Some(model);
                model.compute_part_transforms_into(&anim(model), transforms);
                Fit::Set(i)
            }
        }
    }
}

#[cfg(test)]
mod cull_tests {
    use super::*;

    /// The table holds exactly what the direct computation gives, and only a
    /// polar bear's sphere depends on its stand animation.
    #[test]
    fn cached_cull_spheres_match_the_direct_ones() {
        for &kind in EntityKind::ALL {
            for is_baby in [false, true] {
                let direct = cull_sphere(kind, is_baby, 0.0);
                let cached = cached_cull_sphere(kind, is_baby);
                assert_eq!(direct.0.to_bits(), cached.0.to_bits(), "{kind:?} {is_baby}");
                assert_eq!(direct.1.to_bits(), cached.1.to_bits(), "{kind:?} {is_baby}");
                if kind != EntityKind::PolarBear {
                    assert_eq!(cull_sphere(kind, is_baby, 0.7), direct, "{kind:?}");
                }
            }
        }
        assert_ne!(
            cull_sphere(EntityKind::PolarBear, false, 0.7),
            cull_sphere(EntityKind::PolarBear, false, 0.0)
        );
    }
}
