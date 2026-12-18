//! EntityRenderer set-up: new, reloads, camera, player skins.

#[allow(unused_imports)]
use super::*;

impl EntityRenderer {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
        lightmap: &Lightmap,
        multi_draw: bool,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let texture_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, texture_layout, lightmap.layout],
            None,
        );

        let [
            translucent_culled_pipeline,
            pipeline,
            culled_pipeline,
            body_translucent_pipeline,
            eyes_pipeline,
            swirl_pipeline,
            water_mask_pipeline,
        ] = create_pipelines(device, targets, pipeline_layout);
        let outline_pipelines = [rhi::CullMode::None, rhi::CullMode::Back]
            .map(|cull_mode| create_outline_pipeline(device, pipeline_layout, cull_mode));

        let defs = mob_definitions();

        let camera_uniforms = |label| {
            util::create_uniform_sets(
                device,
                camera_layout,
                size_of::<CameraUniform>() as u64,
                label,
            )
        };
        let (camera_sets, camera_buffers) = camera_uniforms("entity_camera_uniform");
        let (gui_camera_sets, gui_camera_buffers) = camera_uniforms("entity_gui_camera_uniform");
        // Per-instance data is a vertex buffer (bound at binding 1), not an
        // SSBO: MoltenVK can't translate a storage-buffer read in a vertex
        // shader.
        // Eternal: written whole every frame, so cached system memory: the
        // copy into video memory was the frame's largest memcpy.
        let instances = |label| {
            (0..crate::renderer::MAX_FRAMES_IN_FLIGHT)
                .map(|_| {
                    rhi::backend::Buffer::new(
                        device,
                        label,
                        (MAX_INSTANCES * size_of::<EntityInstance>()) as u64,
                        rhi::BufferUsages::VERTEX,
                        stream_location(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let instance_buffers = instances("entity_instances");
        let gui_instance_buffers = instances("entity_gui_instances");
        // Eternal: by target (camera, shadow, GUI), then frame in flight.
        // The shadow target's are placeholders until a shader pack's first
        // shadow pass makes them (`ensure_shadow_buffers`).
        let indirect = [MAX_INDIRECT, 0, GUI_INDIRECT]
            .into_iter()
            .flat_map(|capacity| {
                (0..crate::renderer::MAX_FRAMES_IN_FLIGHT)
                    .map(move |_| std::sync::Mutex::new(indirect_commands(device, capacity)))
            })
            .collect();

        let texture_sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);
        let texture_sampler_repeat =
            rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST_REPEAT);
        let armor_assets = load_armor_assets(device, texture_layout, texture_sampler, resources);
        let armor_meshes = build_armor_meshes(device);

        let mut mobs = eternal_world::light::fast_hash::Map::default();
        // Eternal: one upload per distinct mesh, across every mob.
        let mut meshes = MeshCache::default();

        for def in defs {
            let mut build = |v: VariantDef| {
                build_variants(
                    device,
                    texture_layout,
                    texture_sampler,
                    texture_sampler_repeat,
                    resources,
                    &mut meshes,
                    v,
                )
            };
            let adult_variants: Vec<MobVariant> =
                def.adult.into_iter().flat_map(&mut build).collect();
            let baby_variants = def.baby.map(&mut build);
            let mut adult_overlays: Vec<Vec<MobVariant>> =
                def.adult_overlays.into_iter().map(&mut build).collect();
            let mut baby_overlays: Vec<Vec<MobVariant>> =
                def.baby_overlays.into_iter().map(&mut build).collect();

            link_overlays(&adult_variants, &mut adult_overlays);
            if let Some(baby) = &baby_variants {
                link_overlays(baby, &mut baby_overlays);
            }

            if let Some(n) = expected_variant_count(def.kind) {
                assert_eq!(
                    adult_variants.len(),
                    n,
                    "{:?} adult variant pool != variant order length",
                    def.kind
                );
                if let Some(baby) = &baby_variants {
                    assert_eq!(
                        baby.len(),
                        n,
                        "{:?} baby variant pool != variant order length",
                        def.kind
                    );
                }
            }

            mobs.insert(
                def.kind,
                MobEntry {
                    adult_variants,
                    baby_variants,
                    adult_overlays,
                    baby_overlays,
                    anim: def.anim,
                },
            );
        }
        meshes.release(device);

        let mut renderer = Self {
            pipeline,
            culled_pipeline,
            translucent_culled_pipeline,
            body_translucent_pipeline,
            eyes_pipeline,
            swirl_pipeline,
            water_mask_pipeline,
            water_mask_records: Vec::new(),
            outline_pipelines,
            outline_records: Default::default(),
            pack_layers: Default::default(),
            scratch_owners: Vec::new(),
            equipment_mats_hint: std::sync::atomic::AtomicUsize::new(0),
            part_indices: std::sync::Mutex::default(),
            transform_pool: Vec::new(),
            anim_memo: Default::default(),
            pre_posed: false,
            hand_frames: Default::default(),
            instance_count: 0,
            pipeline_layout,
            camera_layout,
            texture_layout,
            camera_sets,
            camera_buffers,
            lightmap_set: lightmap.group,
            pack_binding: None,
            pack_pbr_sets: Vec::new(),
            instance_buffers,
            shadow_instance_buffers: Vec::new(),
            gui_camera_sets,
            gui_camera_buffers,
            gui_instance_buffers,
            indirect,
            multi_draw,
            frame_serial: std::sync::atomic::AtomicU64::new(0),
            texture_sampler,
            texture_sampler_repeat,
            mobs,
            armor_assets,
            armor_meshes,
            player_skins: Default::default(),
            features: Default::default(),
        };
        // Eternal: the pack's random textures and custom models.
        renderer.load_entity_features(device, resources);
        renderer
    }

    pub fn reload_armor_assets(
        &mut self,
        device: &rhi::backend::Device,
        resources: &dyn ResourceManager,
    ) {
        destroy_armor_assets(device, &mut self.armor_assets);
        self.armor_assets =
            load_armor_assets(device, self.texture_layout, self.texture_sampler, resources);
    }

    /// Refresh fixed sheets without discarding player skins or model buffers.
    /// The caller has retired in-flight draws before replacing bindings.
    pub fn reload_textures(
        &mut self,
        device: &rhi::backend::Device,
        resources: &dyn ResourceManager,
    ) {
        // Eternal: back to vanilla's models and textures, reloaded below.
        self.unload_entity_features(device);
        for entry in self.mobs.values_mut() {
            for variant in entry
                .adult_variants
                .iter_mut()
                .chain(entry.baby_variants.iter_mut().flatten())
                .chain(entry.adult_overlays.iter_mut().flatten())
                .chain(entry.baby_overlays.iter_mut().flatten())
            {
                let texture = load_entity_texture(
                    device,
                    resources,
                    variant.texture_keys,
                    variant.fallback_size,
                );
                let sampler = match variant.overlay_kind {
                    OverlayKind::SwirlAdditive => self.texture_sampler_repeat,
                    _ => self.texture_sampler,
                };
                variant.texture_set.replace(
                    device,
                    self.texture_layout,
                    &util::texture_binding(texture.handle(), sampler),
                );
                std::mem::replace(&mut variant.texture, texture).destroy(device);
                let pbr = load_entity_pbr(device, resources, variant.texture_keys);
                for old in std::mem::replace(&mut variant.pbr, pbr)
                    .into_iter()
                    .flatten()
                {
                    old.destroy(device);
                }
            }
        }
        self.load_entity_features(device, resources);
    }

    /// Eternal: makes the shadow target's instance and indirect buffers,
    /// which only a shader pack's shadow pass draws with, before its first
    /// one: 5.25 MiB of instances and 0.75 MiB of commands vanilla never used.
    /// Kept once made, as a pack stays on for the session.
    pub fn ensure_shadow_buffers(&mut self, device: &rhi::backend::Device) {
        if !self.shadow_instance_buffers.is_empty() {
            return;
        }
        self.shadow_instance_buffers = (0..crate::renderer::MAX_FRAMES_IN_FLIGHT)
            .map(|_| {
                rhi::backend::Buffer::new(
                    device,
                    "entity_shadow_instances",
                    (MAX_INSTANCES * size_of::<EntityInstance>()) as u64,
                    rhi::BufferUsages::VERTEX,
                    stream_location(),
                )
            })
            .collect();
        let frames = crate::renderer::MAX_FRAMES_IN_FLIGHT;
        for slot in &self.indirect[SHADOW_TARGET * frames..(SHADOW_TARGET + 1) * frames] {
            let mut commands = slot.lock().unwrap_or_else(|e| e.into_inner());
            // The placeholder held no commands, so no frame drew from it.
            let placeholder =
                std::mem::replace(&mut *commands, indirect_commands(device, MAX_INDIRECT));
            placeholder.buffer.destroy(device);
        }
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        let bytes = bytemuck::bytes_of(uniform);
        self.camera_buffers[frame].write(bytes);
    }

    /// Vanilla `GuiEntityRenderer`: `info`, posed in GUI pixel space by its
    /// [`EntityRenderInfo::gui_pose`], drawn through `view_proj` and lit by
    /// `Lighting.Entry.ENTITY_IN_UI`. The caller clears and scissors the box.
    pub fn draw_in_gui(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        info: &EntityRenderInfo,
        view_proj: glam::Mat4,
    ) {
        let uniform = CameraUniform::with_view_proj(view_proj).with_entity_in_ui_light();
        self.gui_camera_buffers[frame].write(bytemuck::bytes_of(&uniform));
        let everywhere = [[0.0, 0.0, 0.0, 1.0]; 6];
        self.draw(
            pass,
            frame,
            std::slice::from_ref(info),
            &everywhere,
            glam::DVec3::ZERO,
            glam::DVec3::ZERO,
            f32::MAX,
            DrawTarget::Gui,
        );
    }

    pub fn update_player_skin(
        &mut self,
        device: &rhi::backend::Device,
        uuid: &uuid::Uuid,
        skin: &eternal_game::player::skin::SkinData,
        retired: &mut util::Retired,
        uploads: &mut util::TextureUploads,
    ) {
        if !self.player_skins.contains_key(uuid) && self.player_skins.len() >= MAX_PLAYER_SKINS {
            tracing::warn!("Player skin cache full; keeping fallback texture for {uuid}");
            return;
        }

        // Eternal: filled on the next frame's command buffer, not by a
        // submit that waits for the GPU; up to three textures a skin.
        let texture = uploads.create_sampled_texture(
            device,
            "player_skin_texture",
            &skin.pixels,
            skin.width,
            skin.height,
        );
        let set = util::create_texture_group(
            device,
            self.texture_layout,
            texture.handle(),
            self.texture_sampler,
        );

        let mut extra = |image: &Option<eternal_game::player::skin::CapeImage>, label| {
            image.as_ref().map(|image| {
                let texture = uploads.create_sampled_texture(
                    device,
                    label,
                    &image.pixels,
                    image.width,
                    image.height,
                );
                let set = util::create_texture_group(
                    device,
                    self.texture_layout,
                    texture.handle(),
                    self.texture_sampler,
                );
                (texture, set)
            })
        };
        let cape = extra(&skin.cape, "player_cape_texture");
        let elytra = extra(&skin.elytra, "player_elytra_texture");
        if let Some(old) = self.player_skins.insert(
            uuid.to_owned(),
            PlayerSkinTexture {
                texture,
                set,
                slim: skin.slim,
                cape,
                elytra,
            },
        ) {
            retire_skin(old, retired);
        }

        tracing::debug!(
            "Player skin loaded for {uuid}: {}x{}",
            skin.width,
            skin.height
        );
    }

    // Eternal: a frame still in flight may draw with a skin being dropped,
    // so it's freed once those frames have finished.
    pub fn remove_player_skin(&mut self, uuid: &uuid::Uuid, retired: &mut util::Retired) {
        if let Some(skin) = self.player_skins.remove(uuid) {
            retire_skin(skin, retired);
        }
    }

    pub fn clear_player_skins(&mut self, retired: &mut util::Retired) {
        for (_, skin) in self.player_skins.drain() {
            retire_skin(skin, retired);
        }
    }

    pub(super) fn player_skin(&self, info: &EntityRenderInfo) -> Option<&PlayerSkinTexture> {
        if info.entity_kind != EntityKind::Player {
            return None;
        }
        self.player_skins.get(info.player_uuid.as_ref()?)
    }

    pub(super) fn player_texture_set(
        &self,
        info: &EntityRenderInfo,
        fallback: rhi::backend::BindGroup,
    ) -> rhi::backend::BindGroup {
        self.player_skin(info).map_or(fallback, |skin| skin.set)
    }
}

/// A player's skin textures, freed once the frames drawing them finish.
fn retire_skin(skin: PlayerSkinTexture, retired: &mut util::Retired) {
    retired.retire(skin.texture, skin.set);
    for (texture, set) in skin.cape.into_iter().chain(skin.elytra) {
        retired.retire(texture, set);
    }
}

/// Eternal: one target's indirect commands for one frame in flight, room for
/// `capacity` (a 4-byte placeholder for none).
fn indirect_commands(device: &rhi::backend::Device, capacity: usize) -> IndirectCommands {
    IndirectCommands {
        buffer: rhi::backend::Buffer::new(
            device,
            "entity_indirect",
            (capacity * 16) as u64,
            rhi::BufferUsages::INDIRECT,
            rhi::MemoryLocation::Host,
        ),
        capacity,
        used: 0,
        stamp: (usize::MAX, 0),
    }
}

/// Eternal: where per-frame vertex data the CPU rewrites whole each frame
/// lives. `ETERNAL_PERF_OFF=stream` puts it back in video memory.
pub(crate) fn stream_location() -> rhi::MemoryLocation {
    if rhi::perf_off("stream") {
        rhi::MemoryLocation::Host
    } else {
        rhi::MemoryLocation::HostStream
    }
}
