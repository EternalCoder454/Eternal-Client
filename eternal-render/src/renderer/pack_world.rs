//! Drawing the world through a shader pack.

#[allow(unused_imports)]
use super::*;

impl Renderer {
    /// Draws a world frame's geometry and full-screen passes through the
    /// selected shader pack, before the swapchain pass draws its `final`;
    /// `false` when no pack draws this frame.
    pub(super) fn render_pack_world(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        mode: &RenderMode,
    ) -> bool {
        use eternal_shaderpack::programs::Stage;
        use eternal_terrain::chunk::buffer::Band;
        use pipelines::entity_renderer::PackLayer;
        use pipelines::shaderpack::{PackFrame, PackGeometry, PackRenderer};
        let RenderMode::World {
            sky,
            moving_blocks,
            entities,
            block_entities,
            render_distance,
            hand_light,
            eyes_in_water,
            weather,
            item_entities,
            destroy_info,
            block_render,
            block_outline,
            cloud_mode,
            distant_terrain,
            ..
        } = mode
        else {
            return false;
        };
        if self.camera.top_down().is_some() {
            return false;
        }
        let outline = shown_outline(
            &self.camera,
            self.core_lines_hide_camera_block,
            *block_outline,
        );
        let screen = [
            self.swapchain.extent.width as f32,
            self.swapchain.extent.height as f32,
        ];
        let dimension = match sky.skybox {
            eternal_game::world::environment::Skybox::Overworld => "minecraft:overworld",
            eternal_game::world::environment::Skybox::End => "minecraft:the_end",
            eternal_game::world::environment::Skybox::None => "minecraft:the_nether",
        };
        let Some((files, built)) = &mut self.shader_pack else {
            return false;
        };
        if built.as_ref().is_some_and(|p| p.dimension() != dimension)
            && let Some(mut pack) = built.take()
        {
            // Eternal: retired, not waited out.
            self.retired.defer(move |device| pack.destroy(device));
        }
        if built.is_none() {
            // Eternal: the programs compile on a worker; the world draws
            // without the pack until they are done.
            let job = match self.pack_compile.take() {
                Some(job) if job.dimension == dimension => job,
                _ => async_reload::PackCompile::spawn(Arc::clone(files), dimension),
            };
            if !job.is_finished() {
                self.pack_compile = Some(job);
                return false;
            }
            let programs = match job.join() {
                Ok(programs) => programs,
                Err(e) => {
                    tracing::error!("Shader pack {} failed: {e}", files.name);
                    self.pack_error = Some(e.to_string()); // Eternal
                    self.shader_pack = None;
                    return false;
                }
            };
            // Eternal: an atlas built while no pack was selected has no
            // LabPBR atlases yet; the pack binds them, so they come first.
            if let Err(e) = self.atlas.ensure_pbr(&self.ctx.device) {
                tracing::warn!("LabPBR atlases: {e}");
            }
            match PackRenderer::with_programs(
                &self.ctx.device,
                files,
                programs,
                dimension,
                self.swapchain.extent,
                self.swapchain.targets(),
                &self.atlas,
                &self.lightmap,
            ) {
                Ok(mut pack) => {
                    if let Some(states) = &self.pack_block_states {
                        pack.write_block_states(&self.ctx.device, states);
                    }
                    *built = Some(pack);
                }
                Err(e) => {
                    tracing::error!("Shader pack {} failed: {e}", files.name);
                    self.pack_error = Some(e.to_string()); // Eternal
                    self.shader_pack = None;
                    return false;
                }
            }
        }
        let Some(mut pack) = self.shader_pack.as_mut().and_then(|(_, p)| p.take()) else {
            return false;
        };
        // Eternal: Render Scale draws the pack at the world's image's size.
        pack.resize(&self.ctx.device, self.swapchain.extent);
        // Eternal: a target, image or buffer that didn't fit in video memory
        // (built, or resized here or with the window) turns the pack off.
        if let Some(error) = pack.take_alloc_failure() {
            tracing::error!("Shader pack turned off: {error}");
            self.pack_error = Some(format!(
                "Not enough video memory for this shader pack at this size. \
                 Try a lower resolution or Render Scale, or a lighter pack. ({error})"
            ));
            self.retired.defer(move |device| pack.destroy(device));
            self.shader_pack = None;
            return false;
        }
        pack.gpu_timer = self.gpu_timer.take(); // Eternal: per-stage pack stamps

        let device = &self.ctx.device;
        let (view, projection) = self.camera.pack_matrices();
        let (near, _) = self.camera.planes();
        // Eternal: distant terrain through the pack's `dh_terrain`.
        let distant_on = *distant_terrain > 0 && self.distant.is_some() && pack.has_distant();
        let (dh_projection, dh_near) = self
            .camera
            .pack_distant_projection(eternal_terrain::distant::gpu::DISTANT_FAR);
        let pack_distant = distant_on.then_some(pipelines::shaderpack::PackDistant {
            projection: dh_projection,
            near: dh_near,
            far: eternal_terrain::distant::gpu::DISTANT_FAR,
            render_distance: (*distant_terrain * 16) as f32,
        });
        let anchor = self.camera.anchor();
        let eye = self.camera_render_position();
        let attributes = &sky.attributes;
        pack.prepare(
            frame,
            &PackFrame {
                view,
                projection,
                camera: eye,
                eye: self.camera.eye_from_anchor(),
                anchor: anchor.as_ivec3(),
                day_time: sky.day_time,
                sun_angle_degrees: attributes.sun_angle,
                moon_phase: attributes.moon_phase,
                rain: sky.rain(),
                fog_color: sky.fog_color,
                sky_color: attributes.sky_color,
                fog: [attributes.fog_start_distance, attributes.fog_end_distance],
                near,
                // Iris's `far` is vanilla `GameRenderer.getRenderDistance`,
                // the render distance in blocks, not the depth's far plane
                // (four times that, or more here): packs fog the chunks'
                // edge with it, and Complementary's `dh_terrain` discards
                // distant terrain nearer than 0.4 of it.
                far: (*render_distance * 16) as f32,
                eye_light: [
                    f32::from(hand_light.block()) * 16.0,
                    f32::from(hand_light.sky()) * 16.0,
                ],
                eye_in_water: match sky.fog_effects.fluid {
                    super::fog::CameraFluid::Lava => 2,
                    super::fog::CameraFluid::PowderSnow => 3,
                    super::fog::CameraFluid::None => i32::from(*eyes_in_water),
                },
                night_vision: sky.fog_effects.night_vision,
                darkness: sky.fog_effects.darkness,
                screen_brightness: self.lightmap.brightness(),
                atlas_size: [self.atlas.size, self.atlas.height],
                world: self.pack_world.clone(),
                cloud_height: attributes.cloud_height, // Eternal:
                distant: pack_distant,
            },
        );
        // Eternal: `dhDepthTex` gets its own target only while distant
        // terrain draws through the pack.
        pack.use_distant_depth(device, distant_on);
        pack.clear(encoder, sky.fog_color);
        self.moving_block_buffers
            .upload(device, frame, moving_blocks);
        let terrain_box = pack.shadow_settings().terrain_box();
        let view_planes = self.camera.frustum_planes();
        let view_cull = pack.shadow_view_cull();
        let shadow_planes = pack.shadow_view_projection().map(|shadow| {
            let planes = Camera::planes_from_view_projection(shadow);
            let light =
                chunk::shadow_light::toward_light(shadow).map_or([0.0; 3], |l| l.to_array()); // Eternal:
            self.chunk_buffers.dispatch_shadow_cull(
                device,
                encoder,
                frame,
                &planes,
                anchor,
                eye,
                light,
                terrain_box,
                view_cull.then_some(&view_planes),
            );
            planes
        });

        let chunks = &self.chunk_buffers;
        let moving_blocks = &self.moving_block_buffers;
        let cutout_prepass = !rhi::perf_off("cutout_prepass");
        let solid_prepass = cutout_prepass && !rhi::perf_off("solid_prepass");
        let terrain = |pack: &mut PackRenderer, geometry, view| {
            if let Some((mut pass, binding)) = pack.begin_geometry(device, encoder, frame, geometry)
            {
                pass.set_bind_group(3, pack.atlas_group);
                for layer in [Layer::Solid, Layer::Cutout] {
                    // Eternal: solid terrain through the early-depth copy
                    // (`shaderpack::early_z`), cutout through the pack's own.
                    if let Some(early) = binding.variant {
                        pass.set_pipeline(if layer == Layer::Solid {
                            &early
                        } else {
                            &binding.pipeline
                        });
                    }
                    // Eternal: Iris's terrain alpha reference per layer.
                    let reference: f32 = if layer == Layer::Cutout { 0.5 } else { 0.0 };
                    pass.set_push_constants(
                        rhi::ShaderStages::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&reference),
                    );
                    // Eternal: solid's depth first too, through the cutout
                    // pre-pass pipeline (alpha reference 0 here), so the
                    // early-depth shading below runs once per visible pixel:
                    // Complementary at 4K, terrain 0.03-0.06 ms less in every
                    // run. A pack fading chunks out gets it for the near band
                    // only, the sections its fade never discards in.
                    if layer == Layer::Solid
                        && solid_prepass
                        && let Some((pre, _)) = binding.cutout
                    {
                        pass.set_pipeline(&pre);
                        let near = if binding.fades { Band::Near } else { Band::All };
                        chunks.draw_band_with(&pass, frame, layer, view, near, &mut |id, v| {
                            pack.bind_arena(device, &pass, id, v)
                        });
                        moving_blocks.draw(&pass, frame, layer, &mut |id, v| {
                            pack.bind_arena(device, &pass, id, v)
                        });
                        pass.set_pipeline(binding.variant.as_ref().unwrap_or(&binding.pipeline));
                    }
                    // Eternal: cutout's depth first, then shading over it
                    // (`Program::cutout`).
                    if layer == Layer::Cutout
                        && let Some((pre, _)) = binding.cutout.filter(|_| cutout_prepass)
                    {
                        pass.set_pipeline(&pre);
                        chunks.draw_indirect_with(&pass, frame, layer, view, &mut |id, v| {
                            pack.bind_arena(device, &pass, id, v)
                        });
                        moving_blocks.draw(&pass, frame, layer, &mut |id, v| {
                            pack.bind_arena(device, &pass, id, v)
                        });
                    }
                    if layer == Layer::Cutout
                        && let Some((_, main)) = binding.cutout.filter(|_| cutout_prepass)
                    {
                        pass.set_pipeline(&main);
                    }
                    // Eternal: a pack fading chunks into distant terrain
                    // draws the solid sections near the eye through the
                    // early-depth copy and the far ring through its own
                    // program, whose fade discards depth too (`Band`).
                    let band = if layer == Layer::Solid && binding.fades {
                        Band::Near
                    } else {
                        Band::All
                    };
                    // Eternal: each arena's vertices bound for `at_midBlock`.
                    chunks.draw_band_with(&pass, frame, layer, view, band, &mut |id, v| {
                        pack.bind_arena(device, &pass, id, v)
                    });
                    moving_blocks.draw(&pass, frame, layer, &mut |id, v| {
                        pack.bind_arena(device, &pass, id, v)
                    });
                    if band == Band::Near {
                        pass.set_pipeline(&binding.pipeline);
                        chunks.draw_band_with(
                            &pass,
                            frame,
                            layer,
                            view,
                            Band::Far,
                            &mut |id, v| pack.bind_arena(device, &pass, id, v),
                        );
                    }
                }
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        };
        let water = |pack: &mut PackRenderer, geometry, view| {
            if let Some((pass, _)) = pack.begin_geometry(device, encoder, frame, geometry) {
                pass.set_bind_group(3, pack.atlas_group);
                chunks.draw_indirect_with(&pass, frame, Layer::Translucent, view, &mut |id, v| {
                    pack.bind_arena(device, &pass, id, v)
                });
                moving_blocks.draw(&pass, frame, Layer::Translucent, &mut |id, v| {
                    pack.bind_arena(device, &pass, id, v)
                });
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        };
        let cull_distance = entity_cull_distance(*render_distance);
        // Eternal: the shadow pass's own limit (`entityShadowDistanceMul`).
        let shadow_entity_distance = cull_distance.min(pack.shadow_settings().entity_distance());
        let entity_renderer = &mut self.entity_renderer;
        let mut draw_entities =
            |pack: &mut PackRenderer, geometry, frustum: &[[f32; 4]; 6], shadow: DrawTarget| {
                // Eternal: the shadow target's buffers wait for the first
                // shadow pass.
                if matches!(shadow, DrawTarget::Shadow(_)) {
                    entity_renderer.ensure_shadow_buffers(device);
                }
                if let Some((mut pass, binding)) =
                    pack.begin_geometry(device, encoder, frame, geometry)
                {
                    entity_renderer.pack_binding = Some(binding);
                    entity_renderer.draw(
                        &mut pass,
                        frame,
                        entities,
                        frustum,
                        anchor,
                        eye,
                        if matches!(shadow, DrawTarget::Shadow(_)) {
                            shadow_entity_distance
                        } else {
                            cull_distance
                        },
                        shadow,
                    );
                    entity_renderer.pack_binding = None;
                    pack.end_geometry(encoder, pass, geometry, frame);
                }
            };
        let particles = &self.particle_pipeline;
        // Iris draws opaque particles before deferred and translucent ones
        // after water, where vanilla submits each layer.
        let draw_particles = |pack: &mut PackRenderer, translucent: bool| {
            let geometry = if translucent {
                PackGeometry::ParticlesTranslucent
            } else {
                PackGeometry::Particles
            };
            if particles.has_layer(translucent)
                && let Some((pass, _)) = pack.begin_geometry(device, encoder, frame, geometry)
            {
                particles.draw_pack(&pass, frame, translucent);
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        };
        let block_entity_pipeline = &mut self.block_entity_pipeline;
        let mut draw_block_entities = |pack: &mut PackRenderer, geometry| {
            if let Some((mut pass, binding)) = pack.begin_geometry(device, encoder, frame, geometry)
            {
                block_entity_pipeline.pack_binding = Some(binding);
                let items = if geometry == PackGeometry::ShadowBlockEntities {
                    block_entities.items
                } else {
                    block_entities.camera()
                };
                block_entity_pipeline.draw(device, &mut pass, frame, anchor, items);
                block_entity_pipeline.pack_binding = None;
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        };

        // Iris's shadow pass: terrain, entities and block entities from the
        // sun or moon, `shadowtex1` copied before its translucents.
        // TODO: `shadowDistanceRenderMul` and `entityShadowDistanceMul`.
        // Eternal: the pack's `setup` and `begin` compute programs.
        pack.begin_compute(device, encoder, frame);
        if let Some(planes) = shadow_planes {
            terrain(&mut pack, PackGeometry::ShadowTerrain, View::Shadow);
            let casters = DrawTarget::Shadow(pack.shadow_casters);
            draw_entities(&mut pack, PackGeometry::ShadowEntities, &planes, casters);
            draw_block_entities(&mut pack, PackGeometry::ShadowBlockEntities);
            pack.copy_opaque_depth(encoder, true);
            water(&mut pack, PackGeometry::ShadowWater, View::Shadow);
        }
        pack.run_full_screen(device, encoder, frame, Stage::Prepare);
        // Drawn underwater too, as Iris does; the pack fogs it.
        // TODO: skipped in lava and powder snow, or under an effect that
        // blocks the sky (`LevelRenderer.addSkyPass`).
        let draws: Vec<_> = self
            .sky_pipeline
            .horizon(sky, *render_distance)
            .filter(|_| pack.horizon)
            .into_iter()
            .chain(
                self.sky_pipeline
                    .draws(&self.camera, sky, pack.sun_path_rotation()),
            )
            .collect();
        let sky_first = rhi::perf_off("sky_late");
        if sky_first {
            pack.draw_sky(device, encoder, frame, &self.sky_pipeline, &draws);
        }

        let frustum = self.camera.frustum_planes();
        terrain(&mut pack, PackGeometry::Terrain, View::Camera);
        // Eternal: the sky after opaque terrain, on the far plane: the depth
        // test skips every pixel terrain covers.
        if !sky_first {
            pack.draw_sky(device, encoder, frame, &self.sky_pipeline, &draws);
        }
        // Eternal: distant terrain culled against the pack's depth, then its
        // opaque sections through `dh_terrain` into the pack's targets and
        // its own depth, where the chunks drew nothing.
        let distant_eye = eye;
        let distant_drew = match self.distant.as_mut().filter(|_| distant_on) {
            Some(distant) => {
                distant.buffers.update_roots(distant_eye);
                let drew = distant.buffers.top_count() > 0;
                if drew {
                    distant.pipeline.render(
                        device,
                        encoder,
                        frame,
                        &mut distant.buffers,
                        &self.camera,
                        distant_eye,
                        *render_distance,
                        pack.frame_depth(),
                        self.swapchain.extent,
                        sky.cardinal_light.table(),
                        None,
                    );
                    let draw = pack_distant_draw(&distant.buffers, distant_eye);
                    if let Some(pass) = pack.begin_distant(
                        device,
                        encoder,
                        frame,
                        PackGeometry::Distant,
                        &draw,
                        dh_projection,
                    ) {
                        use eternal_terrain::distant::gpu::Region;
                        // This frame's list, built by the render above.
                        distant.buffers.draw_listed(&pass, Region::Opaque);
                        pack.end_geometry(encoder, pass, PackGeometry::Distant, frame);
                    }
                }
                drew
            }
            None => false,
        };
        draw_entities(
            &mut pack,
            PackGeometry::Entities,
            &frustum,
            DrawTarget::Camera,
        );
        draw_block_entities(&mut pack, PackGeometry::BlockEntities);
        // Eternal: dropped and thrown items through `gbuffers_entities`,
        // the block-break cracks through `gbuffers_damagedblock`, as Iris
        // draws them; what they leave out still draws late.
        if !item_entities.is_empty()
            && let Some((mut pass, binding)) =
                pack.begin_geometry(device, encoder, frame, PackGeometry::Items)
        {
            pass.set_bind_group(3, pack.atlas_group);
            self.item_entity_pipeline
                .draw_pack(&mut pass, binding.pipeline, item_entities);
            pack.end_geometry(encoder, pass, PackGeometry::Items, frame);
        }
        self.pack_drew_cracks = false;
        if !destroy_info.is_empty()
            && let Some((mut pass, binding)) =
                pack.begin_geometry(device, encoder, frame, PackGeometry::DamagedBlock)
        {
            self.block_overlay_pipeline.draw_pack(
                &mut pass,
                frame,
                binding.pipeline,
                *block_render,
                destroy_info,
                anchor,
            );
            self.pack_drew_cracks = true;
            pack.end_geometry(encoder, pass, PackGeometry::DamagedBlock, frame);
        }
        // TODO: `separateEntityDraws`, which draws these after translucent
        // terrain instead.
        for layer in PackLayer::ALL {
            if !entity_renderer.has_pack_layer(layer) {
                continue;
            }
            let geometry = layer.geometry();
            if let Some((mut pass, binding)) = pack.begin_geometry(device, encoder, frame, geometry)
            {
                entity_renderer.pack_binding = Some(binding);
                // Eternal: entity textures' own LabPBR maps.
                entity_renderer.pack_pbr_sets = entity_renderer
                    .pbr_textures()
                    .into_iter()
                    .filter_map(|maps| {
                        Some((maps[0], pack.pbr_sampler_set(device, geometry, maps)?))
                    })
                    .collect();
                entity_renderer.draw_pack_layer(&mut pass, frame, layer);
                entity_renderer.pack_binding = None;
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        }
        draw_particles(&mut pack, false);
        pack.copy_opaque_depth(encoder, false);
        pack.run_full_screen(device, encoder, frame, Stage::Deferred);
        // Eternal: distant water through `dh_water`, farther than any chunk's.
        if distant_drew && let Some(distant) = &self.distant {
            let draw = pack_distant_draw(&distant.buffers, distant_eye);
            if let Some(pass) = pack.begin_distant(
                device,
                encoder,
                frame,
                PackGeometry::DistantWater,
                &draw,
                dh_projection,
            ) {
                distant
                    .buffers
                    .draw_bound(&pass, eternal_terrain::distant::gpu::Region::Translucent);
                pack.end_geometry(encoder, pass, PackGeometry::DistantWater, frame);
            }
        }
        water(&mut pack, PackGeometry::Water, View::Camera);
        draw_particles(&mut pack, true);
        // Eternal: rain and snow through `gbuffers_weather`, after the
        // translucents, as Iris draws them.
        if let Some((pass, _)) = pack.begin_geometry(device, encoder, frame, PackGeometry::Weather)
        {
            self.weather_pipeline
                .draw_pack(&pass, frame, &self.camera, sky, weather);
            pack.end_geometry(encoder, pass, PackGeometry::Weather, frame);
        }
        // Eternal: vanilla's clouds through `gbuffers_clouds`, as Iris draws
        // them, into the pack's buffers rather than over its final image.
        self.pack_drew_clouds = false;
        if pack.vanilla_clouds()
            && !*eyes_in_water
            && let Some((mut pass, binding)) =
                pack.begin_geometry(device, encoder, frame, PackGeometry::Clouds)
        {
            pass.set_bind_group(3, pack.white_group);
            self.pack_drew_clouds = self.cloud_pipeline.draw_pack(
                &mut pass,
                frame,
                binding.pipeline,
                &self.camera,
                sky,
                *cloud_mode,
            );
            pack.end_geometry(encoder, pass, PackGeometry::Clouds, frame);
        }
        // Eternal: the block outline through `gbuffers_line`, as Iris draws
        // it, so it takes the pack's fog and lighting.
        self.pack_drew_outline = false;
        if let Some((origin, boxes)) = outline
            && let Some((mut pass, binding)) =
                pack.begin_geometry(device, encoder, frame, PackGeometry::Lines)
        {
            pass.set_bind_group(3, pack.white_group);
            self.block_outline_pipeline.draw_pack(
                &mut pass,
                frame,
                binding.pipeline,
                boxes,
                origin,
                screen,
            );
            self.pack_drew_outline = true;
            pack.end_geometry(encoder, pass, PackGeometry::Lines, frame);
        }
        // Eternal: name tags and sign text through
        // `gbuffers_entities_translucent`, as Iris draws vanilla's `TEXT`
        // types, the see-through layer first as vanilla does; whatever a
        // pack can't draw is left to the late pass.
        for (geometry, see_through) in [
            (PackGeometry::TextSeeThrough, true),
            (PackGeometry::Text, false),
        ] {
            if self.world_text_pipeline.has_draws(frame)
                && let Some((mut pass, binding)) =
                    pack.begin_geometry(device, encoder, frame, geometry)
            {
                self.world_text_pipeline.draw_pack(
                    device,
                    &mut pass,
                    frame,
                    see_through,
                    &binding.pipeline,
                    pack.white_group,
                );
                pack.end_geometry(encoder, pass, geometry, frame);
            }
        }
        pack.run_full_screen(device, encoder, frame, Stage::Composite);
        // TODO: weather, clouds, dropped items, thrown items, item frames,
        // paintings, XP orbs, a burning entity's flames and entity shadows
        // through their `gbuffers_*` programs; chunk borders over the pack's
        // depth.
        self.gpu_timer = pack.gpu_timer.take(); // Eternal
        if let Some((_, slot)) = &mut self.shader_pack {
            *slot = Some(pack);
        }
        true
    }
}
