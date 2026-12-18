//! Drawing: the frame's entity pass, water masks, pack layers, outlines, and
//! teardown.

#[allow(unused_imports)]
use super::*;

impl EntityRenderer {
    /// Draws `entities` for the camera, or into a shader pack's shadow maps
    /// with `shadow`, which leaves the camera's outlines alone.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        entities: &[EntityRenderInfo],
        frustum: &[[f32; 4]; 6],
        anchor: glam::DVec3,
        eye: glam::DVec3,
        cull_dist: f32,
        target: DrawTarget,
    ) {
        // Eternal: taken whether or not the draw goes on, so it never
        // outlives its frame.
        let pre_posed = target == DrawTarget::Camera && std::mem::take(&mut self.pre_posed);
        if target == DrawTarget::Camera {
            self.outline_records = Default::default();
            self.pack_layers = Default::default();
        }
        // Eternal: the shadow buffers are made by `ensure_shadow_buffers`
        // before a pack's first shadow pass.
        if entities.is_empty()
            || (matches!(target, DrawTarget::Shadow(_)) && self.shadow_instance_buffers.is_empty())
        {
            return;
        }
        // Eternal: Settings' Custom Entity Models.
        self.sync_entity_features();
        let emissive_on = self.features.any_emissive()
            && eternal_models::optifine_entity::random_textures_enabled();

        // Build the per-frame instance buffer + draw records on the CPU
        // (immutable reads of self.mobs), grouped by variant so each (variant,
        // part) becomes a single instanced draw. `vis`/`groups` borrow
        // self.mobs and are dropped at the end of this block.
        // Eternal: the instances are written straight into the target's
        // mapped buffer, taken out of `self` meanwhile so `self` stays free
        // to borrow, and put back below; last frame's owner list is reused.
        let mut buffer = std::mem::take(&mut self.target_buffers(target)[frame]);
        // `EntityInstance` is plain data of 4-byte alignment; the buffer is
        // `MAX_INSTANCES` of them, and mapped memory is aligned far beyond 4.
        let mut instances = Instances::new(
            bytemuck::cast_slice_mut(buffer.mapped_bytes_mut()),
            std::mem::take(&mut self.scratch_owners),
        );
        let mut pool = std::mem::take(&mut self.transform_pool);
        // Eternal: a crowd is posed on several threads first, the camera's
        // by `pre_pose` before its layers; the loop below finds each pose
        // in the memo, and the camera's part transforms with it.
        if target != DrawTarget::Gui && !pre_posed {
            self.pose_crowd(
                entities,
                |info, entry| {
                    drawn_in(info, entry, target, frustum, eye, cull_dist)
                        .then_some(target == DrawTarget::Camera)
                },
                &mut pool,
            );
        }
        let (opaque, armor, culled, translucent, body, eyes, swirl, water_mask, outline) = {
            // Eternal: sized for every entity; the pool is mostly in the
            // pose memo by now, so its length says little.
            let mut vis: Vec<VisEntity> = Vec::with_capacity(entities.len());
            for info in entities {
                let Some(entry) = self.mobs.get(&info.entity_kind) else {
                    continue;
                };
                if !drawn_in(info, entry, target, frustum, eye, cull_dist) {
                    continue;
                }
                let variant = entry.base_variant(info.is_baby, self.effective_variant_index(info));
                let entity_mat = Self::entity_matrix(info, anchor);
                // A pack's shadow pass draws before the camera's, the last
                // user.
                let (anim, posed) = if target == DrawTarget::Camera {
                    self.take_memo_pose(entry.anim, variant, info)
                } else {
                    let anim = self.with_memo_anim(entry.anim, variant, info, Clone::clone);
                    (anim, None)
                };
                // Shared with every overlay that isn't `own_pivots`.
                let part_transforms = posed.unwrap_or_else(|| {
                    let mut part_transforms = pool.pop().unwrap_or_default();
                    variant
                        .mesh
                        .model
                        .compute_part_transforms_into(&anim, &mut part_transforms);
                    part_transforms
                });
                vis.push(VisEntity {
                    info,
                    entry,
                    variant,
                    model: &variant.mesh.model,
                    entity_mat,
                    anim,
                    part_transforms,
                    follows_pack: variant.cem.is_some() && self.features.cem_shown,
                });
            }
            if vis.is_empty() {
                // Its borrow of `self.mobs` ends before `self` is lent out
                // whole below.
                drop(vis);
                self.scratch_owners = instances.into_owners();
                self.target_buffers(target)[frame] = buffer;
                self.transform_pool = pool;
                return;
            }

            // Opaque pass: base model + opaque overlays (sheep wool, villager
            // clothing). Overlay layers are exactly coplanar with the base and
            // rely on LessOrEqual depth + draw order to win, so emit in layer
            // phases (all bases, then slot 0 across all entities, then slot
            // 1, ...) — interleaving per entity would let a shared group
            // created by an earlier entity draw a later entity's lower layer
            // after its upper one.
            let mut opaque = VariantGroups::default();
            let mut culled = VariantGroups::default();
            let mut translucent = VariantGroups::default();
            // An invisible glowing mob's parts that only leave their outline.
            let mut outline_only = VariantGroups::default();
            // Translucent bodies, drawn after their translucent layers.
            let mut translucent_bodies = Vec::new();
            // Eternal: emissive textures, drawn with the eyes.
            let mut emissive = VariantGroups::default();
            for (vi, v) in vis.iter().enumerate() {
                let base = v.variant;
                let texture_set =
                    self.player_texture_set(v.info, features::texture_set(base, v.info));
                if emissive_on
                    && body_route(v.info) == Route::Draw
                    && let Some(set) = features::emissive_set(base, v.info)
                {
                    emissive.add(base, set, (vi, WHITE_TINT, NO_OVERLAY, [0.0, 0.0]));
                }
                let overlay = overlay_color(v.info, v.info.white_overlay_progress);
                let member = (vi, v.info.base_tint(), overlay, [0.0, 0.0]);
                match body_route(v.info) {
                    Route::Draw if base.overlay_kind == OverlayKind::OpaqueCulled => {
                        culled.add(base, texture_set, member);
                    }
                    Route::Draw if base.overlay_kind == OverlayKind::BodyTranslucent => {
                        translucent_bodies.push((base, texture_set, member));
                    }
                    Route::Draw => opaque.add(base, texture_set, member),
                    Route::Translucent => {
                        let [r, g, b, a] = v.info.base_tint();
                        translucent.add(
                            base,
                            texture_set,
                            (vi, [r, g, b, a * SEEN_ALPHA], member.2, member.3),
                        );
                    }
                    Route::OutlineOnly => outline_only.add(base, texture_set, member),
                    Route::Skip => {}
                }
            }
            for slot in 0..MAX_OVERLAYS {
                for (vi, v) in vis.iter().enumerate() {
                    if slot >= v.entry.overlays(v.info.is_baby).len() {
                        continue;
                    }
                    let overlay = v.entry.overlay_variant(
                        v.info.is_baby,
                        slot,
                        v.info.overlay_variants()[slot],
                    );
                    let group = match overlay.overlay_kind {
                        OverlayKind::Opaque => &mut opaque,
                        OverlayKind::OpaqueCulled => &mut culled,
                        _ => continue,
                    };
                    if let Some(tint) = v.info.overlay_tints()[slot] {
                        let member = (vi, tint, overlay_color(v.info, 0.0), [0.0, 0.0]);
                        add_layer(v.info, overlay, member, group, &mut outline_only);
                    }
                }
            }

            let mut body = collect_overlays(&vis, OverlayKind::BodyTranslucent, &mut outline_only);
            for (base, texture_set, member) in translucent_bodies {
                body.add(base, texture_set, member);
            }
            let mut eyes = collect_overlays(&vis, OverlayKind::EyesTranslucent, &mut outline_only);
            eyes.append(&mut emissive);
            let swirl = collect_overlays(&vis, OverlayKind::SwirlAdditive, &mut outline_only);
            let water_mask = collect_overlays(&vis, OverlayKind::WaterMask, &mut outline_only);

            // Vanilla's EMISSIVE eyes and swirl skip the lightmap; Iris lights
            // the swirl through `gbuffers_entities`.
            let opaque = opaque.emit(&vis, &mut instances, false);
            let armor = self.collect_armor_draws(&vis, &mut instances);
            let culled = culled.emit(&vis, &mut instances, false);
            let translucent = translucent.emit(&vis, &mut instances, false);
            let body = body.emit(&vis, &mut instances, false);
            let eyes = eyes.emit(&vis, &mut instances, true);
            let swirl = swirl.emit(&vis, &mut instances, self.pack_binding.is_none());
            let water_mask = water_mask.emit(&vis, &mut instances, false);
            let outline_only = outline_only.emit(&vis, &mut instances, false);
            // Eyes and the energy swirl don't affect the outline; vanilla's
            // outline-only parts use the unculled `RenderTypes.outline`.
            let outline = [
                outline_records(
                    &[&opaque, &armor, &body, &outline_only],
                    &vis,
                    &mut instances,
                ),
                outline_records(&[&culled, &translucent], &vis, &mut instances),
            ];
            pool.extend(vis.into_iter().map(|v| v.part_transforms));
            (
                opaque,
                armor,
                culled,
                translucent,
                body,
                eyes,
                swirl,
                water_mask,
                outline,
            )
        };

        // The buffer holds its capacity's worth (the cap is far above any
        // realistic entity count, so overflow only drops the tail with a
        // warning).
        let count = instances.len().min(instances.capacity());
        if instances.len() > count {
            tracing::warn!(
                "Entity instances ({}) exceed cap {}, dropping excess",
                instances.len(),
                count
            );
        }
        self.scratch_owners = instances.into_owners();
        let handle = buffer.handle();
        self.target_buffers(target)[frame] = buffer;
        let buffer = handle;
        if target == DrawTarget::Camera {
            self.instance_count = count;
            self.outline_records = outline;
            // TODO: under a shader pack, through its translucent entity
            // program.
            self.water_mask_records = if self.pack_binding.is_none() {
                water_mask
            } else {
                Vec::new()
            };
        }
        self.transform_pool = pool;
        let camera = if target == DrawTarget::Gui {
            self.gui_camera_sets[frame]
        } else {
            self.camera_sets[frame]
        };

        let indirect_target = match target {
            DrawTarget::Camera => 0,
            DrawTarget::Shadow(_) => SHADOW_TARGET,
            DrawTarget::Gui => 2,
        };
        let pack_pipeline = self.pack_binding.map(|pack| pack.pipeline);
        for (layer, pipeline, records) in [
            (None, self.pipeline, opaque),
            (None, self.pipeline, armor),
            (None, self.culled_pipeline, culled),
            (
                Some(PackLayer::TranslucentCulled),
                self.translucent_culled_pipeline,
                translucent,
            ),
            (
                Some(PackLayer::Translucent),
                self.body_translucent_pipeline,
                body,
            ),
            (Some(PackLayer::Eyes), self.eyes_pipeline, eyes),
            (Some(PackLayer::Swirl), self.swirl_pipeline, swirl),
        ] {
            match layer {
                Some(layer) if pack_pipeline.is_some() && target == DrawTarget::Camera => {
                    self.pack_layers[layer as usize].extend(records);
                }
                _ => {
                    let pipeline = pack_pipeline.unwrap_or(pipeline);
                    self.record_pass(
                        pass,
                        camera,
                        buffer,
                        pipeline,
                        &records,
                        count,
                        (indirect_target, frame),
                    );
                }
            }
        }
    }

    /// Eternal: `target`'s instance buffers, one per frame in flight.
    fn target_buffers(&mut self, target: DrawTarget) -> &mut Vec<rhi::backend::Buffer> {
        match target {
            DrawTarget::Shadow(_) => &mut self.shadow_instance_buffers,
            DrawTarget::Gui => &mut self.gui_instance_buffers,
            DrawTarget::Camera => &mut self.instance_buffers,
        }
    }

    /// The last `draw`'s boat water patches, which vanilla's
    /// `FeatureRenderDispatcher.executeTranslucent` draws last, just before
    /// translucent terrain.
    pub fn draw_water_masks(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        let buffer = self.instance_buffers[frame].handle();
        self.record_pass(
            pass,
            self.camera_sets[frame],
            buffer,
            self.water_mask_pipeline,
            &self.water_mask_records,
            self.instance_count,
            (0, frame),
        );
    }

    /// Whether the last `draw` kept any of `layer` for a pack pass.
    pub fn has_pack_layer(&self, layer: PackLayer) -> bool {
        !self.pack_layers[layer as usize].is_empty()
    }

    /// Draws, and drops, the last `draw`'s `layer` through the bound pack
    /// program.
    pub fn draw_pack_layer(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        layer: PackLayer,
    ) {
        let Some(pack) = self.pack_binding else {
            return;
        };
        let pipeline = match layer {
            PackLayer::TranslucentCulled | PackLayer::Swirl => {
                pack.variant.unwrap_or(pack.pipeline)
            }
            PackLayer::Translucent | PackLayer::Eyes => pack.pipeline,
        };
        let buffer = self.instance_buffers[frame].handle();
        let records = std::mem::take(&mut self.pack_layers[layer as usize]);
        self.record_pass(
            pass,
            self.camera_sets[frame],
            buffer,
            pipeline,
            &records,
            self.instance_count,
            (0, frame),
        );
    }

    /// Whether the last `draw` left any glowing outline to draw.
    pub fn has_outlines(&self) -> bool {
        self.outline_records
            .iter()
            .any(|records| !records.is_empty())
    }

    /// The last `draw`'s glowing outlines, into the outline target's pass.
    pub fn draw_outlines(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        let buffer = self.instance_buffers[frame].handle();
        for (pipeline, records) in self.outline_pipelines.iter().zip(&self.outline_records) {
            self.record_pass(
                pass,
                self.camera_sets[frame],
                buffer,
                *pipeline,
                records,
                self.instance_count,
                (0, frame),
            );
        }
    }

    pub(super) fn record_pass(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        camera: rhi::backend::BindGroup,
        instances: rhi::backend::BufferHandle,
        pipeline: rhi::backend::RenderPipeline,
        records: &[DrawRecord],
        count: usize,
        (indirect_target, frame): (usize, usize),
    ) {
        if records.is_empty() {
            return;
        }
        let mut commands = self.indirect
            [indirect_target * crate::renderer::MAX_FRAMES_IN_FLIGHT + frame]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let stamp = (
            frame,
            self.frame_serial.load(std::sync::atomic::Ordering::Relaxed),
        );
        if commands.stamp != stamp {
            commands.stamp = stamp;
            commands.used = 0;
        }
        let kept = |r: &DrawRecord| r.first_instance as usize + r.instance_count as usize <= count;
        pass.set_pipeline(&pipeline);
        // Per-instance data (binding 1) is the same buffer for the whole pass;
        // gl_InstanceIndex (incl. firstInstance) indexes into it.
        pass.set_vertex_buffer(1, instances);
        let mut last_vb = rhi::backend::BufferHandle::default();
        let mut last_texture_set = rhi::backend::BindGroup::default();
        let mut rest = records;
        while let Some((r, after)) = rest.split_first() {
            if !kept(r) {
                rest = after;
                continue; // dropped by the capacity clamp above
            }
            // Eternal: the run of parts sharing this mesh and texture.
            let run_len = 1 + after
                .iter()
                .take_while(|next| {
                    next.vertex_buffer == r.vertex_buffer
                        && next.texture_set == r.texture_set
                        && kept(next)
                })
                .count();
            let (run, after) = rest.split_at(run_len);
            rest = after;
            if r.vertex_buffer != last_vb || r.texture_set != last_texture_set {
                match &self.pack_binding {
                    Some(pack) => {
                        pass.set_bind_groups(0, &pack.sets);
                        pass.set_bind_group(3, r.texture_set);
                        // Eternal: the texture's own `normals` and `specular`.
                        if let Some(set) = r.pbr.and_then(|normal| {
                            self.pack_pbr_sets
                                .iter()
                                .find(|(n, _)| *n == normal)
                                .map(|&(_, set)| set)
                        }) {
                            pass.set_bind_group(1, set);
                        }
                    }
                    None => pass.set_bind_groups(0, &[camera, r.texture_set, self.lightmap_set]),
                }
                pass.set_vertex_buffer(0, r.vertex_buffer);
                last_vb = r.vertex_buffer;
                last_texture_set = r.texture_set;
            }
            let used = commands.used;
            if self.multi_draw
                && run.len() > 1
                && used + run.len() <= commands.capacity
                && !rhi::perf_off("indirect")
            {
                // `VkDrawIndirectCommand`: vertex count, instance count,
                // first vertex, first instance.
                for (i, r) in run.iter().enumerate() {
                    let command = [
                        r.part_count,
                        r.instance_count,
                        r.part_start,
                        r.first_instance,
                    ];
                    commands
                        .buffer
                        .write_at((used + i) * 16, bytemuck::cast_slice(&command));
                }
                pass.draw_indirect(
                    commands.buffer.handle(),
                    (used * 16) as u64,
                    run.len() as u32,
                    16,
                );
                commands.used += run.len();
            } else {
                for r in run {
                    pass.draw(
                        r.part_count,
                        r.instance_count,
                        r.part_start,
                        r.first_instance,
                    );
                }
            }
        }
    }

    /// Eternal: every mob texture's LabPBR maps, normal then specular.
    pub fn pbr_textures(&self) -> Vec<[rhi::backend::TextureHandle; 2]> {
        self.mobs
            .values()
            .flat_map(|entry| {
                entry
                    .adult_variants
                    .iter()
                    .chain(entry.baby_variants.iter().flatten())
                    .chain(entry.adult_overlays.iter().flatten())
                    .chain(entry.baby_overlays.iter().flatten())
            })
            .filter_map(|v| v.pbr.as_ref().map(|[n, s]| [n.handle(), s.handle()]))
            .collect()
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.destroy_pipelines(device);
        [
            self.translucent_culled_pipeline,
            self.pipeline,
            self.culled_pipeline,
            self.body_translucent_pipeline,
            self.eyes_pipeline,
            self.swirl_pipeline,
            self.water_mask_pipeline,
        ] = create_pipelines(device, targets, self.pipeline_layout);
    }

    pub(super) fn destroy_pipelines(&self, device: &rhi::backend::Device) {
        for pipeline in [
            self.translucent_culled_pipeline,
            self.pipeline,
            self.culled_pipeline,
            self.body_translucent_pipeline,
            self.eyes_pipeline,
            self.swirl_pipeline,
            self.water_mask_pipeline,
        ] {
            pipeline.destroy(device);
        }
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        destroy_armor_assets(device, &mut self.armor_assets);
        self.unload_entity_features(device);

        util::destroy_buffers(device, &mut self.camera_buffers);
        util::destroy_buffers(device, &mut self.instance_buffers);
        util::destroy_buffers(device, &mut self.shadow_instance_buffers);
        util::destroy_buffers(device, &mut self.gui_camera_buffers);
        util::destroy_buffers(device, &mut self.gui_instance_buffers);
        for commands in self.indirect.drain(..) {
            commands
                .into_inner()
                .unwrap_or_else(|e| e.into_inner())
                .buffer
                .destroy(device);
        }
        util::destroy_bind_groups(device, self.gui_camera_sets.drain(..));

        for mesh in self
            .armor_meshes
            .humanoid
            .iter_mut()
            .chain(self.armor_meshes.husk.iter_mut())
            .chain(self.armor_meshes.wither_skeleton.iter_mut())
            .chain(self.armor_meshes.zombie_villager.iter_mut())
            .chain(self.armor_meshes.piglin.iter_mut())
            .chain(self.armor_meshes.armor_stand.iter_mut())
            .chain(self.armor_meshes.small_armor_stand.iter_mut())
            .chain(self.armor_meshes.llama_decor.iter_mut())
            .chain([&mut self.armor_meshes.baby_llama_decor])
            .chain(self.armor_meshes.happy_ghast_harness.iter_mut())
            .chain([&mut self.armor_meshes.strider_saddle])
            .chain(self.armor_meshes.elytra.iter_mut())
            .chain([
                &mut self.armor_meshes.pig_saddle,
                &mut self.armor_meshes.horse_armor,
                &mut self.armor_meshes.wolf_armor,
            ])
            .chain(self.armor_meshes.equine_saddles.iter_mut().flatten())
        {
            std::mem::take(&mut mesh.vertex_buffer).destroy(device);
        }

        self.texture_sampler.destroy(device);
        self.texture_sampler_repeat.destroy(device);

        // Eternal: taken by value, as a mesh is freed by its last holder.
        for (_, entry) in self.mobs.drain() {
            let MobEntry {
                adult_variants,
                baby_variants,
                adult_overlays,
                baby_overlays,
                ..
            } = entry;
            let variants = adult_variants
                .into_iter()
                .chain(baby_variants.into_iter().flatten())
                .chain(adult_overlays.into_iter().flatten())
                .chain(baby_overlays.into_iter().flatten());
            for v in variants {
                release_mesh(device, v.mesh);
                v.texture.destroy(device);
                v.texture_set.destroy(device);
                for map in v.pbr.into_iter().flatten() {
                    map.destroy(device);
                }
            }
        }
        for (_, skin) in self.player_skins.drain() {
            free_player_skin_texture(device, skin);
        }

        self.destroy_pipelines(device);
        for pipeline in self.outline_pipelines {
            pipeline.destroy(device);
        }
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.camera_layout.destroy(device);
        self.texture_layout.destroy(device);
    }
}

/// Eternal: whether the camera's pass keeps `info` by the occlusion,
/// distance and frustum tests (vanilla `EntityRenderer.shouldRender`), which
/// cull its layers with it: what it holds and wears on its head. Unlike
/// [`drawn_in`], an invisible mob passes: its items still draw.
pub fn camera_may_draw(
    info: &EntityRenderInfo,
    frustum: &[[f32; 4]; 6],
    eye: glam::DVec3,
    cull_dist: f32,
) -> bool {
    !info.occluded && (info.skip_cull || entity_visible(info, frustum, eye, cull_dist))
}

/// Whether `info` is drawn into `target` this frame: by the target, the
/// occlusion and frustum tests, and whether it has anything to draw.
pub(super) fn drawn_in(
    info: &EntityRenderInfo,
    entry: &MobEntry,
    target: DrawTarget,
    frustum: &[[f32; 4]; 6],
    eye: glam::DVec3,
    cull_dist: f32,
) -> bool {
    let drawn = match target {
        DrawTarget::Shadow(casters) => casters.casts(info.pack_shadow),
        DrawTarget::Camera => info.pack_shadow != PackShadow::FirstPersonPlayer,
        DrawTarget::Gui => true,
    };
    drawn
        && !(target == DrawTarget::Camera && info.occluded)
        && (info.skip_cull || entity_visible(info, frustum, eye, cull_dist))
        && !draws_nothing(info, entry)
}
