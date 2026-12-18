//! The frame: every pass in order.

#[allow(unused_imports)]
use super::*;

impl Renderer {
    pub(super) fn render_frame(
        &mut self,
        window: &Window,
        hide_cursor: bool,
        clear_color: [f32; 4],
        mut mode: RenderMode<'_>,
    ) -> Result<(), RendererError> {
        // Eternal: `ETERNAL_TEST_DEVICE_LOST_SECS=<n>`: every frame from n
        // seconds after the first fails as a lost device would, to test the
        // game closing cleanly (`app::note_render_error`).
        static LOSE_AT: std::sync::LazyLock<Option<std::time::Instant>> =
            std::sync::LazyLock::new(|| {
                let secs: u64 = std::env::var("ETERNAL_TEST_DEVICE_LOST_SECS")
                    .ok()?
                    .parse()
                    .ok()?;
                Some(std::time::Instant::now() + std::time::Duration::from_secs(secs))
            });
        if LOSE_AT.is_some_and(|at| std::time::Instant::now() >= at) {
            return Err(RendererError::Gpu(rhi::backend::Error::DeviceLost));
        }
        if self.suspended {
            return Ok(());
        }
        // Eternal: the slow-frame log's steps; what the caller did since its
        // last checkpoint (`render_world`'s preparation) goes first.
        eternal_core::slow_frames::lap_render("prepare");
        self.apply_fetched_skin();
        if self.swapchain_dirty {
            // Eternal: minimised on Windows (drivers report out of date
            // there); rebuilt once it has a size again, not at 1x1, which
            // the surface's 0x0 limit forbids.
            if self.swapchain.surface_is_empty(&self.ctx) {
                // Eternal: nothing is drawn while minimised, but the game
                // goes on: skins, heads and maps are replaced and chunks
                // remeshed, and what they free waited for a frame that never
                // came (memory climbed for hours of AFK). With the GPU idle
                // once, it's all freed on the spot.
                if !self.minimized_idle {
                    self.ctx.device.wait_idle();
                    self.minimized_idle = true;
                }
                self.retired.destroy_all(&self.ctx.device);
                self.chunk_buffers.begin_frame(&self.ctx.device);
                return Ok(());
            }
            self.minimized_idle = false;
            self.recreate_swapchain()?;
        }
        eternal_core::slow_frames::lap_render("skin_swapchain");

        let frame = self.frames.index();
        // Eternal: a frame that failed halfway left Render Scale's image in.
        self.swapchain.leave_scaled();

        let t_fence = std::time::Instant::now();
        self.frames.wait(&self.ctx.device)?;
        let fence_ms = t_fence.elapsed().as_secs_f32() * 1000.0;
        eternal_core::slow_frames::lap_render("frames.wait");

        // Eternal: the title panorama only takes video memory in the menus.
        match mode {
            RenderMode::World { .. } => self
                .panorama_pipeline
                .park(&self.ctx.device, &mut self.retired),
            RenderMode::MainMenu { .. } => self
                .panorama_pipeline
                .unpark(&self.ctx.device, &mut self.retired),
        }
        self.last_timings.gpu = self
            .gpu_timer
            .as_ref()
            .map(|timer| timer.read(&self.ctx.device, frame))
            .unwrap_or_default();

        // Fence signalled: reclaim chunk slices the GPU is now provably done
        // with, and read back any screenshot copy recorded for this frame
        // index.
        eternal_core::slow_frames::lap_render("gpu_timer");
        self.chunk_buffers.begin_frame(&self.ctx.device);
        self.chunk_pipeline.begin_frame(&self.ctx.device);
        eternal_core::slow_frames::lap_render("reclaim/chunks");
        // Eternal: likewise the skins and heads no longer drawn.
        self.retired.tick(&self.ctx.device);
        // Eternal: memory blocks left empty are given back every
        // `RELEASE_EMPTY_EVERY`; between times the allocator keeps one per
        // memory type, so memory freed and taken again soon doesn't stall.
        thread_local! {
            static LAST_RELEASE: std::cell::Cell<Option<std::time::Instant>> =
                const { std::cell::Cell::new(None) };
        }
        const RELEASE_EMPTY_EVERY: std::time::Duration = std::time::Duration::from_secs(15);
        let now = std::time::Instant::now();
        if LAST_RELEASE
            .get()
            .is_none_or(|at| now - at >= RELEASE_EMPTY_EVERY)
        {
            if LAST_RELEASE.get().is_some() {
                let released = self.ctx.device.release_empty_blocks();
                if released > 0 {
                    tracing::debug!("Gave back {} MiB of empty memory blocks", released >> 20);
                }
            }
            LAST_RELEASE.set(Some(now));
        }
        eternal_core::slow_frames::lap_render("reclaim/retired");
        // Eternal: the glowing outline's and the post chains' screen-size
        // targets go once unused for a while, before this frame records.
        self.entity_outline.trim_idle(&mut self.retired);
        if self.post_effects.trim_idle(&mut self.retired) {
            self.point_menu_blur_slot();
        }
        eternal_core::slow_frames::lap_render("reclaim/trim_idle");
        if let Some(distant) = &mut self.distant {
            distant.buffers.begin_frame(&self.ctx.device, frame);
        }
        eternal_core::slow_frames::lap_render("reclaim/distant");
        self.screenshot.collect_ready(frame, &self.ctx.device);
        eternal_core::slow_frames::lap_render("reclaim");

        let t_acquire = std::time::Instant::now();
        let (image_index, suboptimal) =
            match self.frames.acquire(&self.ctx.device, &self.swapchain)? {
                rhi::Acquired::Image { index, suboptimal } => (index, suboptimal),
                rhi::Acquired::OutOfDate => {
                    self.swapchain_dirty = true;
                    return Ok(());
                }
            };
        self.swapchain_dirty |= suboptimal && self.swapchain.surface_resized(&self.ctx);
        let acquire_ms = t_acquire.elapsed().as_secs_f32() * 1000.0;
        eternal_core::slow_frames::lap_render("acquire");

        if let RenderMode::World {
            ref sky,
            render_distance,
            distant_terrain,
            eyes_in_water,
            ..
        } = mode
        {
            let (fog_distance, haze_scale) = self.distant_fog(render_distance, distant_terrain);
            let uniform =
                CameraUniform::new(&self.camera, sky, fog_distance, eyes_in_water, haze_scale)
                    // Eternal: Dynamic Lights.
                    .with_dynamic_lights(&self.dynamic_lights);
            if let Some(distant) = &mut self.distant {
                distant.pipeline.update_camera(frame, &uniform);
            }
            self.chunk_pipeline.update_camera(frame, &uniform);
            self.block_overlay_pipeline.update_camera(frame, &uniform);
            self.block_outline_pipeline.update_camera(frame, &uniform);
            self.entity_renderer.update_camera(frame, &uniform);
            self.entity_shadow_pipeline.update_camera(frame, &uniform);
            self.block_entity_pipeline.update_camera(frame, &uniform);
            self.chunk_border_pipeline.update_camera(frame, &uniform);
            self.hitbox_pipeline.update_camera(frame, &uniform);
            self.item_entity_pipeline.update_camera(frame, &uniform);
            // Eternal: what a pack's core item program reads.
            {
                let (view, projection) = self.camera.pack_matrices();
                let anchor = self.camera.anchor();
                self.item_entity_pipeline
                    .set_core_frame(pipelines::core_item::CoreItemFrame {
                        view,
                        projection,
                        eye: self.camera.eye_from_anchor(),
                        anchor: [anchor.x as i32, anchor.y as i32, anchor.z as i32],
                        fog: uniform.core_fog(),
                        game_time: self.menu_pipeline.core_game_time(),
                        screen: [
                            self.swapchain.extent.width as f32,
                            self.swapchain.extent.height as f32,
                        ],
                    });
            }
            self.weather_pipeline.update_camera(frame, &uniform);
            self.world_border_pipeline.update_camera(frame, &uniform);
            self.custom_geometry_pipeline.update_camera(frame, &uniform);
            self.map_pipeline.update_camera(frame, &uniform);
            self.particle_pipeline.update_camera(frame, &uniform);
            self.world_text_pipeline.update_camera(frame, &uniform);
            self.cloud_pipeline.update_camera(frame, &uniform);
        }

        if hide_cursor {
            window.set_cursor_visible(false);
        }

        let encoder = self.frames.begin(&self.ctx.device)?;
        if let Some(timer) = &mut self.gpu_timer {
            timer.begin_frame(&encoder, frame);
        }
        // Eternal: skins, heads, maps and faces queued since the last frame,
        // before any pass that samples them.
        self.texture_uploads
            .record(&self.ctx.device, &encoder, frame);
        self.atlas.record_animation_upload(&encoder, frame);
        // Eternal: custom animations of entity and other standalone textures.
        custom_anim::record_standalone(&encoder, frame);
        if let Some(distant) = &mut self.distant {
            distant
                .buffers
                .record_model_upload(&self.ctx.device, &encoder, frame);
            distant
                .buffers
                .record_uploads(&self.ctx.device, &encoder, frame);
        }
        self.lightmap.record(&self.ctx.device, &encoder);
        self.gpu_stamp(&encoder, frame, "uploads");

        // Eternal: Render Scale draws the world into an image of its own.
        let scaled = matches!(&mode, RenderMode::World { .. }) && self.begin_scaled_world(&encoder);
        let mut scissor = rhi::Rect::covering(self.swapchain.extent);

        if let RenderMode::World {
            render_distance, ..
        } = &mode
        {
            // Eternal: a pack that fades terrain out by distance has the
            // cull put the solid sections reaching past its fades' reach
            // (`early_z::fade_split` of `far`, its render distance in
            // blocks) in their own band (`early_z::Discards::DistanceFade`).
            let fades = self
                .shader_pack
                .as_ref()
                .and_then(|(_, pack)| pack.as_ref())
                .is_some_and(|pack| pack.terrain_fades());
            let split = if fades {
                eternal_shaderpack::early_z::fade_split(*render_distance as f32 * 16.0)
            } else {
                0.0
            };
            self.chunk_buffers
                .set_split_distance(&self.ctx.device, split);
            let frustum = self.camera.frustum_planes();
            // The eye (including the third-person offset) is the origin the
            // chunk vertex shader renders relative to, so the cull must use it
            // too.
            self.chunk_buffers.dispatch_cull(
                &encoder,
                frame,
                &frustum,
                self.camera.anchor(),
                self.camera_render_position(),
            );
            self.gpu_stamp(&encoder, frame, "cull");
            self.last_timings.sections = self.chunk_buffers.sections_drawn();
            self.last_timings.triangles = self.chunk_buffers.triangles_drawn();
        }

        let player_team_color = match &mode {
            RenderMode::World {
                player_team_color, ..
            } => *player_team_color,
            RenderMode::MainMenu { .. } => None,
        };
        let menu_elements: &mut [MenuElement] = match &mut mode {
            RenderMode::World { overlay, .. } => overlay.as_mut_slice(),
            RenderMode::MainMenu { elements, .. } => elements.as_mut_slice(),
        };
        // Eternal: the collections come out of the renderer for the frame and
        // go back after the menu mesh is built.
        let mut scratch = std::mem::take(&mut self.gui_item_scratch);
        scratch.begin_frame();
        let unique_items = &mut scratch.unique_items;
        let mut add_item = |name: &str, tints: &[u32]| {
            unique_items
                .entry(pipelines::menu_overlay::item_icon_atlas_key(name, tints))
                .or_insert_with(|| (name.to_owned(), tints.to_vec()));
        };
        for elem in menu_elements.iter_mut() {
            match elem {
                MenuElement::ItemIcon {
                    item_name,
                    item_stack,
                    owner,
                    item_tints,
                    ..
                } => {
                    let owner_team_color = owner.and(player_team_color);
                    // Eternal: the selected rod being fished with shows cast.
                    let owner = owner.map(|mut holder| {
                        holder.fishing = holder.selected && self.local_fishing_hand == Some(0);
                        holder
                    });
                    // Eternal: resolved once per stack, holder and team.
                    let assets = &self.render_assets;
                    let resolved = gui_icon_cache::resolve(
                        assets,
                        item_name,
                        item_stack.as_ref(),
                        owner,
                        owner_team_color,
                        || {
                            let model = assets.model_key(
                                item_name,
                                item_stack.as_ref(),
                                &ItemContext::new(DisplayContext::Gui, owner),
                            )?;
                            let tints = assets.item_tint_palette(
                                &model,
                                item_stack.as_ref(),
                                owner_team_color,
                            );
                            Some((model, tints))
                        },
                    );
                    let Some((model, tints)) = resolved else {
                        item_name.clear();
                        continue;
                    };
                    *item_name = model;
                    *item_tints = tints;
                    // A profiled player head bakes with the first of its skins
                    // that has arrived.
                    if let Some(profile) = item_stack
                        .as_ref()
                        .and_then(eternal_game::player::head_profile::HeadProfile::of_stack)
                        && let Some(key) = profile
                            .skin_keys()
                            .find(|key| self.gui_item_pipeline.has_head_skin(key))
                    {
                        *item_name = format!("{HEAD_SKIN_ITEM_PREFIX}{key}");
                    }
                    // Eternal: a foil item's icon bakes with the glint.
                    if item_stack
                        .as_ref()
                        .is_some_and(pipelines::item_glint::has_foil)
                    {
                        item_name.push_str(pipelines::item_glint::GLINT_SUFFIX);
                    }
                    add_item(item_name, item_tints);
                }
                // Vanilla `ClientBundleTooltip` draws its contents with the
                // player as owner.
                // Eternal: and the shulker box's contents likewise.
                MenuElement::BundleTooltip {
                    items, item_icons, ..
                }
                | MenuElement::ShulkerTooltip {
                    items, item_icons, ..
                } => {
                    *item_icons = items
                        .iter()
                        .map(|item| {
                            let pomme_item::ItemStack::Present(data) = item else {
                                return (String::new(), Vec::new());
                            };
                            let Some(model) = self.render_assets.stack_model_key(
                                data,
                                &ItemContext::new(
                                    DisplayContext::Gui,
                                    Some(ItemHolder::RIGHT_HANDED),
                                ),
                            ) else {
                                return (String::new(), Vec::new());
                            };
                            let tints = self.render_assets.item_tint_palette(
                                &model,
                                Some(data),
                                player_team_color,
                            );
                            add_item(&model, &tints);
                            (model, tints)
                        })
                        .collect();
                }
                _ => {}
            }
        }

        let target_slot_px = pipelines::gui_item_atlas::slot_px_for_screen(
            self.swapchain.extent.width as f32,
            self.swapchain.extent.height as f32,
            self.font_options.uniform,
        );
        if target_slot_px != self.gui_item_atlas.slot_px() {
            // Eternal: no wait for the device. The same size atlas is
            // reused with every slot stale; a new size is cleared on this
            // frame's encoder and the old one retires.
            if self.gui_item_atlas.retarget(target_slot_px) {
                let atlas = pipelines::gui_item_atlas::GuiItemAtlas::new_on(
                    &self.ctx.device,
                    target_slot_px,
                    Some(&encoder),
                );
                self.menu_pipeline.set_item_atlas_retiring(
                    &self.ctx.device,
                    atlas.color_texture(),
                    atlas.sampler(),
                    &mut self.retired,
                );
                let mut old = std::mem::replace(&mut self.gui_item_atlas, atlas);
                self.retired.defer(move |device| old.destroy(device));
            }
            // The targets' formats are the same, so the pipelines stay.
            self.gui_item_pipeline
                .set_atlas_px(self.gui_item_atlas.atlas_px());
        }

        if !self.gui_item_atlas.has_space_for_all(unique_items)
            && !self.gui_item_atlas.reclaim_space_for(unique_items)
        {
            tracing::warn!(
                "gui_item_atlas: out of slots for {} unique items; some icons will not render",
                unique_items.len()
            );
        }
        use gui_item_scratch::BakeJob;
        let gui_item_scratch::GuiItemScratch {
            unique_items,
            atlas_uvs,
            bake_list,
        } = &mut scratch;
        for (key, (name, item_tints)) in unique_items.iter() {
            let (name, glint) = pipelines::item_glint::split_glint(name);
            let discard = pipelines::gui_item_atlas::is_animated_item(name) || glint;
            // Eternal: a model drawn past its slot gets the cells around it.
            let span = pipelines::gui_item::icon_span(self.render_assets.get_item_gui_transform(
                if name.starts_with(HEAD_SKIN_ITEM_PREFIX) {
                    "player_head"
                } else {
                    name
                },
            ));
            if let Some((slot, state)) = self.gui_item_atlas.get_or_allocate(key, discard, span) {
                let uv = self.gui_item_atlas.slot_uv(&slot);
                match atlas_uvs.get_mut(key) {
                    Some(old) => *old = uv,
                    None => {
                        atlas_uvs.insert(key.clone(), uv);
                    }
                }
                if !matches!(state, pipelines::gui_item_atlas::SlotState::Ready) {
                    if !name.starts_with(HEAD_SKIN_ITEM_PREFIX) {
                        self.ensure_item_mesh(name);
                    }
                    bake_list.push(BakeJob {
                        slot,
                        name: name.to_owned(),
                        item_tints: item_tints.clone(),
                        display: self.render_assets.get_item_gui_transform(
                            if name.starts_with(HEAD_SKIN_ITEM_PREFIX) {
                                "player_head"
                            } else {
                                name
                            },
                        ),
                        needs_clear: matches!(state, pipelines::gui_item_atlas::SlotState::Stale),
                        glint,
                    });
                }
            } else {
                // Out of slots: no icon, as before the UVs were kept across
                // frames (an old slot may hold another item now).
                atlas_uvs.remove(key);
            }
        }
        scratch.retain_on_screen();
        let bake_list = &scratch.bake_list;
        if !bake_list.is_empty() {
            let mut bake = self
                .gui_item_atlas
                .begin_bake_pass(&self.ctx.device, &encoder);
            let required_tint_colors = bake_list.iter().map(|job| job.item_tints.len()).sum();
            self.gui_item_pipeline.bind_for_bake_pass(
                &self.ctx.device,
                &mut bake,
                frame,
                // Eternal: and each glint copy.
                bake_list.len() + bake_list.iter().filter(|job| job.glint).count(),
                required_tint_colors,
            );
            for job in bake_list.iter() {
                if job.needs_clear {
                    self.gui_item_atlas.clear_slot_color(&bake, &job.slot);
                }
                bake.set_scissor_rect(self.gui_item_atlas.scissor_rect(&job.slot));
                let (sx, sy) = self.gui_item_atlas.slot_origin_pixels(&job.slot);
                if let Some(key) = job.name.strip_prefix(HEAD_SKIN_ITEM_PREFIX) {
                    self.gui_item_pipeline.bake_head_to_slot(
                        &bake,
                        frame,
                        &self.item_entity_pipeline,
                        sx,
                        sy,
                        self.gui_item_atlas.slot_px(),
                        key,
                        job.display,
                    );
                } else {
                    self.gui_item_pipeline.bake_to_slot(
                        &bake,
                        frame,
                        &self.item_entity_pipeline,
                        sx,
                        sy,
                        self.gui_item_atlas.slot_px(),
                        &job.name,
                        job.display,
                        &job.item_tints,
                    );
                }
                if job.glint {
                    self.gui_item_pipeline.bake_glint_to_slot(
                        &mut bake,
                        frame,
                        &self.item_entity_pipeline,
                        sx,
                        sy,
                        self.gui_item_atlas.slot_px(),
                        &job.name,
                        job.display,
                    );
                }
            }
            self.gui_item_atlas.end_bake_pass(&encoder, bake);
        }

        // Eternal: the GUI's item icons and the menu mesh, for the slow-frame
        // log.
        eternal_core::slow_frames::lap_render("gui_prepare");
        let frame_start = std::time::Instant::now();
        if let RenderMode::World {
            particles,
            nameplates,
            signs,
            held_maps,
            hands_held,
            swing_progress,
            main_hand_right,
            hand_light,
            shown_hands,
            render_first_person_hand,
            ..
        } = &mode
        {
            crate::particle_probe::time(crate::particle_probe::Phase::Prepare, || {
                self.particle_pipeline
                    .prepare(&self.ctx.device, frame, &self.camera, particles)
            });
            // Eternal: framed maps, and a held one's arms, background and
            // picture.
            let held_scene = if *render_first_person_hand
                && self.camera.mode == camera::CameraMode::FirstPerson
                && self.camera.top_down().is_none()
            {
                self.held_map_scene(
                    *held_maps,
                    *hands_held,
                    *swing_progress,
                    *main_hand_right,
                    *hand_light,
                    [shown_hands.main, shown_hands.off],
                )
            } else {
                pipelines::held_map::HeldMapScene::default()
            };
            let aspect =
                self.swapchain.extent.width as f32 / (self.swapchain.extent.height as f32).max(1.0);
            let hand_view_proj = pipelines::hand::projection(aspect, self.camera.hud_fov_radians())
                * self.camera.view_effect_matrix();
            eternal_core::slow_frames::lap_render("wp/held_scene");
            let map_quads = std::mem::take(&mut self.map_quads);
            self.map_pipeline.prepare(
                &self.ctx.device,
                frame,
                &map_quads,
                &held_scene.quads,
                hand_view_proj,
            );
            let mut map_quads = map_quads;
            map_quads.clear();
            self.map_quads_spare = map_quads;
            self.held_map_arms = held_scene.arms;
            let camera = (self.camera_render_position() - self.camera.anchor()).as_vec3();
            eternal_core::slow_frames::lap_render("wp/maps");
            let (custom, game_time) = std::mem::take(&mut self.custom_quads);
            self.custom_geometry_pipeline.prepare(
                &self.ctx.device,
                frame,
                camera,
                &custom,
                game_time,
            );
            eternal_core::slow_frames::lap_render("wp/custom_geometry");
            // Eternal: written straight into the frame's mapped buffer.
            let camera_position = self.camera_render_position();
            // A shader pack reads the vertex colours as they are.
            let share_text = self
                .shader_pack
                .as_ref()
                .is_none_or(|(_, pack)| pack.is_none());
            let mut text = self.world_text_pipeline.begin(frame);
            if let Some(glyph_map) = self.menu_pipeline.mc_glyph_map() {
                let anchor = self.camera.anchor();
                pipelines::nameplate::push_nameplates(
                    &mut text,
                    &self.camera,
                    camera_position,
                    anchor,
                    glyph_map,
                    nameplates,
                    share_text,
                );
                pipelines::sign_text::push_signs(
                    &mut text,
                    &mut self.sign_layouts,
                    anchor,
                    camera_position,
                    glyph_map,
                    signs,
                );
                pipelines::text_display::push_text_displays(
                    &mut text,
                    camera,
                    glyph_map,
                    &std::mem::take(&mut self.text_displays),
                );
            }
            let lens = text.finish();
            eternal_core::slow_frames::lap_render("wp/world_text_build");
            self.world_text_pipeline.prepare(frame, lens);
            eternal_core::slow_frames::lap_render("wp/world_text_upload");
        }
        let menu_elements: &[MenuElement] = match &mode {
            RenderMode::World { overlay, .. } => overlay,
            RenderMode::MainMenu { elements, .. } => elements,
        };
        let PreparedMenu {
            portal,
            pre_blur,
            below,
            above,
        } = PreparedMenu::new(&mut self.menu_pipeline, menu_elements, &scratch.atlas_uvs);
        self.gui_item_scratch = scratch;
        if self.menu_pipeline.flush_glyph_uploads(
            &self.ctx.device,
            &encoder,
            frame,
            &mut self.retired,
        ) {
            // Eternal: retired, not waited out.
            self.world_text_pipeline.rebind_font_retiring(
                &self.ctx.device,
                self.menu_pipeline.mc_font_texture(),
                self.menu_pipeline.mc_font_color_texture(),
                self.menu_pipeline.mc_font_sampler(),
                &mut self.retired,
            );
        }
        eternal_core::slow_frames::lap_render("world_prepare");
        let pack_drawn = self.render_pack_world(&encoder, frame, &mode);
        // Eternal: a shader pack's passes stamp no GPU time of their own.
        eternal_core::slow_frames::lap_render("pack_world");
        // Eternal: the pack's scene depth, for what draws over its final
        // pass; a full-screen copy, so only on frames something late will
        // test against it.
        let pack_depth = pack_drawn
            && (rhi::perf_off("depth_copy_skip") || self.late_pack_draws_need_depth(frame, &mode))
            && self
                .shader_pack
                .as_ref()
                .and_then(|(_, p)| p.as_ref())
                .is_some_and(|p| {
                    p.copy_depth_to(&encoder, self.swapchain.depth.handle());
                    true
                });

        // Depth kept past the pass: distant terrain draws against it in
        // passes of its own, then the frame goes on.
        let mut pass = encoder.begin_render_pass(
            &self.ctx.device,
            &self.swapchain.pass_keeping_depth(
                image_index,
                rhi::LoadOp::Clear(clear_color),
                if pack_depth {
                    rhi::LoadOp::Load
                } else {
                    rhi::LoadOp::Clear(1.0)
                },
            ),
        );

        let mut sw = self.swapchain.extent.width as f32;
        let mut sh = self.swapchain.extent.height as f32;

        match &mode {
            RenderMode::World {
                block_render,
                overlay: _,
                swing_progress,
                use_anim,
                held_items,
                preview_items,
                hands_held,
                held_maps,
                main_hand_right,
                hand_light,
                shown_hands,
                player_team_color: _,
                render_first_person_hand,
                destroy_info,
                block_outline,
                show_chunk_borders,
                sky,
                shadows,
                moving_blocks,
                entities,
                item_entities,
                block_entities,
                particles: _,
                nameplates: _,
                signs: _,
                weather,
                world_border,
                cloud_mode,
                render_distance,
                distant_terrain,
                player_preview,
                book_preview,
                entity_preview,
                eyes_in_water,
            } => {
                let cull_ms = if pack_drawn {
                    let mut vanilla_clouds = false;
                    if let Some((_, Some(pack))) = &mut self.shader_pack {
                        pack.draw_final(&self.ctx.device, &mut pass, frame);
                        vanilla_clouds = pack.vanilla_clouds();
                    }
                    // Eternal: packs that don't turn them off get vanilla's
                    // clouds, as with Iris.
                    if vanilla_clouds && !*eyes_in_water && !self.pack_drew_clouds {
                        self.cloud_pipeline.update_and_draw(
                            &mut pass,
                            frame,
                            &self.camera,
                            sky,
                            *cloud_mode,
                        );
                    }
                    // Eternal: what vanilla draws late, over the pack's final
                    // image against its depth (Iris draws these through
                    // `gbuffers_line` and `gbuffers_weather`): the block
                    // outline, rain and snow, chunk borders, hitboxes.
                    let outline = shown_outline(
                        &self.camera,
                        self.core_lines_hide_camera_block,
                        *block_outline,
                    )
                    .filter(|_| !self.pack_drew_outline);
                    if let Some((origin, boxes)) = outline {
                        let screen = [
                            self.swapchain.extent.width as f32,
                            self.swapchain.extent.height as f32,
                        ];
                        self.block_outline_pipeline
                            .draw(&mut pass, frame, boxes, origin, screen);
                    }
                    // Eternal: unless the pack drew them with its own program.
                    if !self.shader_pack.as_ref().is_some_and(|(_, p)| {
                        p.as_ref().is_some_and(|p| {
                            p.has_geometry(pipelines::shaderpack::PackGeometry::Weather)
                        })
                    }) {
                        self.weather_pipeline.update_and_draw(
                            &mut pass,
                            frame,
                            &self.camera,
                            sky,
                            weather,
                        );
                    }
                    if *show_chunk_borders {
                        self.chunk_border_pipeline.draw(&mut pass, frame);
                    }
                    self.hitbox_pipeline.draw(&mut pass, frame);
                    // Eternal: block-break cracks, over the final image against
                    // the pack's depth, unless its `gbuffers_damagedblock` drew
                    // them.
                    if !destroy_info.is_empty() && !self.pack_drew_cracks {
                        self.block_overlay_pipeline.draw_all(
                            &mut pass,
                            frame,
                            *block_render,
                            destroy_info,
                            self.camera.anchor(),
                        );
                    }
                    // Eternal: dropped and thrown items, over the final image
                    // against the pack's depth, until `gbuffers_*` draws them.
                    self.item_entity_pipeline.draw(
                        &self.ctx.device,
                        &mut pass,
                        frame,
                        item_entities,
                    );
                    // Eternal: holograms and name tags, over the final image.
                    self.world_text_pipeline.draw(&mut pass, frame);
                    // Last, as in vanilla: its walls write depth.
                    self.world_border_pipeline.update_and_draw(
                        &mut pass,
                        frame,
                        &self.camera,
                        world_border,
                        *render_distance as f32 * 16.0,
                    );
                    0.0
                } else {
                    // Vanilla water fog hides the sky dome and clouds; the
                    // framebuffer is cleared to the water fog color, so
                    // skipping them tints the view when looking up out of
                    // geometry.
                    let (fog_distance, _) = self.distant_fog(*render_distance, *distant_terrain);
                    if !*eyes_in_water {
                        self.sky_pipeline.update_and_draw(
                            &mut pass,
                            frame,
                            &self.camera,
                            sky,
                            fog_distance,
                        );
                    }
                    self.gpu_stamp(&encoder, frame, "sky");
                    let t_cull = std::time::Instant::now();
                    {
                        // Solid (no discard) first so it lays down depth and
                        // early-Z lets the front-to-back order reject occluded
                        // fragments; cutout after.
                        self.moving_block_buffers
                            .upload(&self.ctx.device, frame, moving_blocks);
                        // Eternal: each quad buffer bound for the vertex
                        // shader to read (`terrain_quad.glsl`).
                        let device = &self.ctx.device;
                        let chunk_pipeline = &mut self.chunk_pipeline;
                        for (layer, cutout) in [(Layer::Solid, false), (Layer::Cutout, true)] {
                            chunk_pipeline.bind(&mut pass, frame, cutout);
                            self.chunk_buffers.draw_indirect_with(
                                &pass,
                                frame,
                                layer,
                                View::Camera,
                                &mut |id, quads| {
                                    chunk_pipeline.bind_quads(device, &pass, id, quads)
                                },
                            );
                            self.moving_block_buffers.draw(
                                &pass,
                                frame,
                                layer,
                                &mut |id, quads| {
                                    chunk_pipeline.bind_quads(device, &pass, id, quads)
                                },
                            );
                        }
                    }
                    let cull_ms = t_cull.elapsed().as_secs_f32() * 1000.0;
                    self.gpu_stamp(&encoder, frame, "terrain");

                    let eye = self.camera_render_position();
                    let draws = self.distant_draws(*distant_terrain);
                    let mut distant = self.distant.as_mut().filter(|_| draws);
                    if let Some(distant) = &mut distant {
                        distant.buffers.update_roots(eye);
                    }
                    // Distant terrain draws after the chunks' solid and cutout
                    // passes: bounded by their depth, into its own image, then
                    // laid into the frame. Nothing to traverse means nothing
                    // to draw or request.
                    if let Some(distant) = distant.filter(|d| d.buffers.top_count() > 0) {
                        let extent = self.swapchain.extent;
                        pass.end();
                        distant.pipeline.render(
                            &self.ctx.device,
                            &encoder,
                            frame,
                            &mut distant.buffers,
                            &self.camera,
                            eye,
                            *render_distance,
                            pipelines::distant::FrameDepth::swapchain(
                                self.swapchain.depth.handle(),
                            ),
                            extent,
                            sky.cardinal_light.table(),
                            self.gpu_timer
                                .as_mut()
                                .filter(|_| pipelines::shaderpack::detail_stamps()),
                        );
                        pass = encoder.begin_render_pass(
                            &self.ctx.device,
                            &self.swapchain.pass_keeping_depth(
                                image_index,
                                rhi::LoadOp::Load,
                                rhi::LoadOp::Load,
                            ),
                        );
                        distant.pipeline.composite(
                            &mut pass,
                            frame,
                            &self.camera,
                            (*render_distance * 16) as f32,
                            (*distant_terrain * 16) as f32,
                        );
                    }

                    self.gpu_stamp(&encoder, frame, "distant");

                    let anchor = self.camera.anchor();

                    if !destroy_info.is_empty() {
                        self.block_overlay_pipeline.draw_all(
                            &mut pass,
                            frame,
                            *block_render,
                            destroy_info,
                            anchor,
                        );
                    }
                    let ent_frustum = self.camera.frustum_planes();
                    let ent_cull_dist = entity_cull_distance(*render_distance);

                    self.entity_shadow_pipeline
                        .draw(&mut pass, frame, shadows, anchor, eye);

                    self.entity_renderer.draw(
                        &mut pass,
                        frame,
                        entities,
                        &ent_frustum,
                        anchor,
                        eye,
                        ent_cull_dist,
                        DrawTarget::Camera,
                    );

                    self.block_entity_pipeline.draw(
                        &self.ctx.device,
                        &mut pass,
                        frame,
                        anchor,
                        block_entities.camera(),
                    );

                    self.item_entity_pipeline.draw(
                        &self.ctx.device,
                        &mut pass,
                        frame,
                        item_entities,
                    );

                    self.custom_geometry_pipeline.draw(&mut pass, frame);
                    self.map_pipeline.draw_world(&mut pass, frame);

                    // Break particles draw after entities but before
                    // translucent water: they write depth, and pomme's water
                    // doesn't, so this lets water blend over particles behind
                    // it (vanilla draws particles after all translucents into a
                    // depth-sharing target).
                    self.particle_pipeline.draw(&mut pass, frame);

                    // After entities, block entities and particles, as
                    // `LevelRenderer.submitFeatures` submits it.
                    // Eternal: a pack's core lines shader may hide the outline
                    // of the block the camera is inside (MineTanki's camera
                    // blocks); vanilla draws it.
                    let hidden = block_outline.as_ref().is_some_and(|(origin, _)| {
                        self.core_lines_hide_camera_block && {
                            let eye = self.camera.eye_from_anchor() - (*origin - anchor).as_vec3();
                            eye.cmpge(glam::Vec3::splat(-0.001)).all()
                                && eye.cmple(glam::Vec3::splat(1.001)).all()
                        }
                    });
                    if let Some((origin, boxes)) = block_outline.as_ref().filter(|_| !hidden) {
                        let origin = (*origin - anchor).as_vec3();
                        // Eternal: in the world's image's pixels.
                        let screen = [
                            self.swapchain.extent.width as f32,
                            self.swapchain.extent.height as f32,
                        ];
                        self.block_outline_pipeline
                            .draw(&mut pass, frame, boxes, origin, screen);
                    }

                    self.gpu_stamp(&encoder, frame, "entities");

                    self.entity_renderer.draw_water_masks(&mut pass, frame);

                    // Translucent terrain draws after opaque terrain and
                    // entities so it blends over them; depth-tested (occluded
                    // by geometry in front) but doesn't write depth.
                    // TODO: vanilla writes depth here and sorts its translucent
                    // quads back to front.
                    {
                        let device = &self.ctx.device;
                        let chunk_pipeline = &mut self.chunk_pipeline;
                        chunk_pipeline.bind_translucent(&mut pass, frame);
                        self.chunk_buffers.draw_indirect_with(
                            &pass,
                            frame,
                            Layer::Translucent,
                            View::Camera,
                            &mut |id, quads| chunk_pipeline.bind_quads(device, &pass, id, quads),
                        );
                        self.moving_block_buffers.draw(
                            &pass,
                            frame,
                            Layer::Translucent,
                            &mut |id, quads| chunk_pipeline.bind_quads(device, &pass, id, quads),
                        );
                    }
                    self.gpu_stamp(&encoder, frame, "translucent");

                    // Clouds draw after opaque world geometry (so terrain
                    // occludes them) and before weather, depth-tested against
                    // the scene.
                    if !*eyes_in_water {
                        self.cloud_pipeline.update_and_draw(
                            &mut pass,
                            frame,
                            &self.camera,
                            sky,
                            *cloud_mode,
                        );
                    }

                    // Weather draws after opaque world geometry (depth-tested
                    // against terrain) but before the depth clear for the hand
                    // pass.
                    self.weather_pipeline.update_and_draw(
                        &mut pass,
                        frame,
                        &self.camera,
                        sky,
                        weather,
                    );

                    if *show_chunk_borders {
                        self.chunk_border_pipeline.draw(&mut pass, frame);
                    }
                    self.hitbox_pipeline.draw(&mut pass, frame);
                    self.world_text_pipeline.draw(&mut pass, frame);
                    // Last in the pass, as in vanilla: the walls write depth,
                    // which would cut off anything drawn behind them after.
                    self.world_border_pipeline.update_and_draw(
                        &mut pass,
                        frame,
                        &self.camera,
                        world_border,
                        *render_distance as f32 * 16.0,
                    );
                    self.gpu_stamp(&encoder, frame, "clouds");
                    cull_ms
                };

                pass.clear_depth(scissor);

                if *render_first_person_hand
                    && self.camera.mode == camera::CameraMode::FirstPerson
                    && self.camera.top_down().is_none()
                {
                    let aspect = sw / sh.max(1.0);
                    let hud_fov = self.camera.hud_fov_radians();
                    // Vanilla applies bobHurt (death + hurt) and bobView to the
                    // first-person arm/item pose stack as well as the world.
                    let view_effect = self.camera.view_effect_matrix();
                    let hand_pose = self.camera.hand_pose();
                    // Vanilla submitArmWithItem draws the bare arm only for an
                    // empty main hand; held items render alone, and an empty
                    // offhand draws nothing. The main arm is the options' one,
                    // which the server echoes back as `getMainArm`.
                    // TODO: the crossbow loading pose, once crossbow use is
                    // tracked.
                    // `FirstPersonHandsAndItemsRenderer`: the sleeve of the
                    // arm drawn.
                    let sleeve = |right: bool| {
                        if right {
                            PlayerModelPart::RightSleeve
                        } else {
                            PlayerModelPart::LeftSleeve
                        }
                        .shown_in(self.skin_parts)
                    };
                    let mut arms = Vec::new();
                    if shown_hands.main && !hands_held[0] {
                        arms.push(pipelines::hand::ArmDraw {
                            model: pipelines::hand::player_arm_model(
                                swing_progress[0],
                                // Eternal: the hand's height.
                                self.inverse_arm_heights[0],
                                *main_hand_right,
                            ),
                            right_arm: *main_hand_right,
                            sleeve: sleeve(*main_hand_right),
                        });
                    }
                    // Eternal: the arms holding a map.
                    arms.extend(
                        self.held_map_arms
                            .iter()
                            .map(|arm| pipelines::hand::ArmDraw {
                                model: arm.model,
                                right_arm: arm.right_arm,
                                sleeve: sleeve(arm.right_arm),
                            }),
                    );
                    self.hand_pipeline.draw_arms(
                        &mut pass,
                        frame,
                        aspect,
                        hud_fov,
                        &arms,
                        view_effect,
                        hand_pose,
                        *hand_light,
                        sky.cardinal_light,
                    );
                    // Eternal: a held map's background and picture.
                    self.map_pipeline.draw_hand(&mut pass, frame);
                    let shown = [shown_hands.main, shown_hands.off];
                    let hands: Vec<_> = (0..2)
                        .filter(|&i| shown[i])
                        // Eternal: a map draws as a map, not its item.
                        .filter(|&i| held_maps[i].is_none())
                        .filter_map(|i| {
                            Some(HeldHand {
                                item: held_items[i].as_ref()?,
                                main_hand: i == 0,
                                right_arm: *main_hand_right == (i == 0),
                                swing_progress: swing_progress[i],
                                use_anim: use_anim[i],
                                // Eternal: the hand's height.
                                inverse_arm_height: self.inverse_arm_heights[i],
                            })
                        })
                        .collect();
                    if !hands.is_empty() {
                        self.held_item_pipeline.update_and_draw(
                            &self.ctx.device,
                            &mut pass,
                            frame,
                            aspect,
                            hud_fov,
                            &hands,
                            &self.item_entity_pipeline,
                            view_effect,
                            hand_pose,
                            *hand_light,
                            sky.cardinal_light,
                        );
                    }
                }

                self.gpu_stamp(&encoder, frame, "hand");

                // Eternal: Render Scale. The world is done: laid over the
                // window's image, the rest draws at the window's size.
                if scaled {
                    let world = self.swapchain.extent;
                    pass.end();
                    self.swapchain.scaled_to_sampled(&encoder);
                    self.swapchain.leave_scaled();
                    let window = self.swapchain.extent;
                    pass = encoder.begin_render_pass(
                        &self.ctx.device,
                        &self
                            .swapchain
                            .pass(image_index, rhi::LoadOp::Clear(clear_color)),
                    );
                    self.world_scaler
                        .draw(&mut pass, window, world, self.upscale_sharpening);
                    sw = window.width as f32;
                    sh = window.height as f32;
                    scissor = rhi::Rect::covering(window);
                    self.gpu_stamp(&encoder, frame, "upscale");
                }

                // Vanilla blits the outline after the hand, before the GUI.
                if self.entity_renderer.has_outlines() || self.item_entity_pipeline.has_outlines() {
                    pass.end();
                    let mut outline = self.entity_outline.begin(&self.ctx.device, &encoder);
                    self.entity_renderer.draw_outlines(&mut outline, frame);
                    self.item_entity_pipeline.draw_outlines(&mut outline, frame);
                    self.entity_outline
                        .finish(&self.ctx.device, &encoder, outline);
                    pass = self.resume_frame_pass(&encoder, image_index);
                    self.entity_outline.composite(&mut pass);
                }

                // Vanilla `applyPostEffects`, straight after the outline.
                // Eternal: skipped where the window can't be copied from.
                if self.post_effects.effect().is_some() && self.swapchain.copyable() {
                    pass.end();
                    self.ensure_post_targets();
                    self.post_effects.apply(
                        &self.ctx.device,
                        &encoder,
                        self.swapchain.image(image_index),
                    );
                    pass = self.resume_frame_pass(&encoder, image_index);
                    self.post_effects.finish(&mut pass);
                }

                self.gpu_stamp(&encoder, frame, "post");

                if portal {
                    self.custom_geometry_pipeline.draw_screen_portal(&mut pass);
                }
                let (blurred_pass, vbase) =
                    self.draw_until_blur(&encoder, image_index, frame, pass, pre_blur);
                pass = blurred_pass;
                let vbase = self.menu_pipeline.draw_prepared(
                    &self.ctx.device,
                    &mut pass,
                    frame,
                    sw,
                    sh,
                    below,
                    vbase,
                );

                // Each preview box gets its depth cleared and its own scissor
                // while the 3D content draws.
                if let Some(p) = player_preview
                    && let Some(rect) = preview_box_rect(p.rect, self.swapchain.extent)
                {
                    pass.clear_depth(rect);
                    pass.set_scissor_rect(rect);
                    // Hands are main then off; arms are right then left.
                    let arm_hand = |arm: usize| usize::from(*main_hand_right != (arm == 0));
                    let arm_poses = [0, 1].map(|arm| {
                        let hand = arm_hand(arm);
                        HumanoidArmPose::for_hand(
                            hands_held[hand],
                            matches!(use_anim[hand], Some(UseAnim::Block)),
                        )
                    });
                    let preview = self.skin_preview.draw_in_box(
                        &mut pass,
                        frame,
                        p,
                        sw,
                        sh,
                        &self.entity_renderer,
                        arm_poses,
                    );
                    let hands: Vec<_> = (0..2)
                        .filter_map(|arm| {
                            let hand = arm_hand(arm);
                            Some(PreviewHand {
                                item: preview_items.as_ref()?[hand].as_ref()?,
                                right_arm: arm == 0,
                                hand: preview.hands[arm],
                            })
                        })
                        .collect();
                    if !hands.is_empty() {
                        self.held_item_pipeline.draw_preview(
                            &self.ctx.device,
                            &mut pass,
                            frame,
                            preview.view_proj,
                            preview.normal_basis,
                            &hands,
                            &self.item_entity_pipeline,
                        );
                    }
                    pass.set_scissor_rect(scissor);
                }

                if let Some(p) = book_preview
                    && let Some(rect) = preview_box_rect(p.rect, self.swapchain.extent)
                {
                    pass.clear_depth(rect);
                    pass.set_scissor_rect(rect);
                    self.book_preview.draw_in_box(&mut pass, frame, *p, sw, sh);
                    pass.set_scissor_rect(scissor);
                }

                if let Some(draw) = entity_preview
                    && let Some(rect) = preview_box_rect(draw.preview.rect, self.swapchain.extent)
                {
                    pass.clear_depth(rect);
                    pass.set_scissor_rect(rect);
                    let view_proj = gui_view_proj(sw, sh);
                    self.entity_renderer.draw_in_gui(
                        &mut pass,
                        frame,
                        &draw.preview.info,
                        view_proj,
                    );
                    let hands: Vec<_> = draw
                        .hands
                        .iter()
                        .map(|(item, right_arm, hand)| PreviewHand {
                            item,
                            right_arm: *right_arm,
                            hand: *hand,
                        })
                        .collect();
                    if !hands.is_empty() {
                        // Already in the box's view space, where its items
                        // are lit.
                        self.held_item_pipeline.draw_preview(
                            &self.ctx.device,
                            &mut pass,
                            frame,
                            view_proj,
                            glam::Mat3::IDENTITY,
                            &hands,
                            &self.item_entity_pipeline,
                        );
                    }
                    pass.set_scissor_rect(scissor);
                }

                self.menu_pipeline.draw_prepared(
                    &self.ctx.device,
                    &mut pass,
                    frame,
                    sw,
                    sh,
                    above,
                    vbase,
                );

                self.last_timings.cull_ms = cull_ms;
                self.last_timings.frame_ms = frame_start.elapsed().as_secs_f32() * 1000.0;
            }
            RenderMode::MainMenu {
                scroll,
                elements: _,
                cursor,
                skin,
            } => {
                let aspect = sw / sh.max(1.0);
                self.panorama_pipeline
                    .draw(&mut pass, frame, *scroll, aspect, 0.0);

                let (blurred_pass, vbase) =
                    self.draw_until_blur(&encoder, image_index, frame, pass, pre_blur);
                pass = blurred_pass;

                if let Some(skin) = *skin {
                    self.skin_preview.draw(
                        &mut pass, frame, aspect, skin.at.0, skin.at.1, skin.scale, cursor.0,
                        cursor.1, sw, sh,
                    );
                }

                let vbase = self.menu_pipeline.draw_prepared(
                    &self.ctx.device,
                    &mut pass,
                    frame,
                    sw,
                    sh,
                    below,
                    vbase,
                );
                self.menu_pipeline.draw_prepared(
                    &self.ctx.device,
                    &mut pass,
                    frame,
                    sw,
                    sh,
                    above,
                    vbase,
                );
            }
        }

        pass.end();
        self.swapchain.ready_to_present(&encoder, image_index);
        self.gpu_stamp(&encoder, frame, "hud");

        // The image is ready to present; grab it first if F2 was pressed.
        self.screenshot.record_if_armed(
            &self.ctx.device,
            &encoder,
            frame,
            self.swapchain.image(image_index),
            self.swapchain.presented_use(),
            self.swapchain.extent,
            self.swapchain.is_bgra(),
            self.swapchain.copyable(),
        );

        self.gui_item_atlas.end_frame();
        eternal_core::slow_frames::lap_render("screenshot_end");

        let t_present = std::time::Instant::now();
        let presented =
            self.frames
                .submit_and_present(encoder, &self.ctx, &self.swapchain, image_index)?;
        self.retired.submitted();
        self.texture_uploads.submitted();
        self.atlas.submitted(&self.ctx.device);
        if let Some(timer) = &mut self.gpu_timer {
            timer.submitted(frame);
        }
        // Eternal: the 4K screenshot frame is on its way; back to the window.
        self.end_big_screenshot();
        match presented {
            rhi::Presented::Done => {}
            rhi::Presented::OutOfDate => self.swapchain_dirty = true,
            rhi::Presented::Suboptimal => {
                self.swapchain_dirty |= self.swapchain.surface_resized(&self.ctx)
            }
        }
        let present_ms = t_present.elapsed().as_secs_f32() * 1000.0;
        eternal_core::slow_frames::lap_render("submit_present");
        self.last_timings.fence_ms = fence_ms;
        self.last_timings.acquire_ms = acquire_ms;
        self.last_timings.present_ms = present_ms;
        // Eternal: the driver counts as working once frames have gone through
        // it, not when the renderer is built: one that fails on its first
        // submissions (a miscompiled shader) restarts on the CPU or the next
        // card, rather than failing every launch. By the fourth submit the
        // second frame's fence has been waited on.
        static SUBMITTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if SUBMITTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 3 {
            eternal_rhi::vulkan::renderer_ready();
        }
        Ok(())
    }
}

impl super::Renderer {
    /// Eternal: whether anything drawn over a shader pack's final image this
    /// frame tests against the pack's depth (`render_frame`'s late draws):
    /// without one the depth copy is skipped.
    fn late_pack_draws_need_depth(&self, frame: usize, mode: &RenderMode<'_>) -> bool {
        let RenderMode::World {
            block_outline,
            show_chunk_borders,
            destroy_info,
            item_entities,
            weather,
            world_border,
            render_distance,
            eyes_in_water,
            ..
        } = mode
        else {
            return false;
        };
        let pack = self.shader_pack.as_ref().and_then(|(_, p)| p.as_ref());
        let vanilla_clouds =
            pack.is_some_and(|p| p.vanilla_clouds()) && !*eyes_in_water && !self.pack_drew_clouds;
        let late_weather = !weather.is_empty()
            && !pack.is_some_and(|p| p.has_geometry(pipelines::shaderpack::PackGeometry::Weather));
        let outline = !self.pack_drew_outline
            && shown_outline(
                &self.camera,
                self.core_lines_hide_camera_block,
                *block_outline,
            )
            .is_some();
        vanilla_clouds
            || late_weather
            || outline
            || *show_chunk_borders
            || self.hitbox_pipeline.has_lines()
            || (!destroy_info.is_empty() && !self.pack_drew_cracks)
            || self.item_entity_pipeline.late_draws(item_entities)
            || self.world_text_pipeline.late_depth_draws(frame)
            || pipelines::world_border::WorldBorderPipeline::visible(
                &self.camera,
                world_border,
                *render_distance as f32 * 16.0,
            )
    }
}
