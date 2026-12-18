//! Settings the frame follows: glint, splash, resize, scale, vsync, pacing,
//! blur, shader packs.

#[allow(unused_imports)]
use super::*;

impl Renderer {
    /// Eternal: the local player's hand holding the rod they fish with.
    pub fn set_local_fishing_hand(&mut self, hand: Option<usize>) {
        self.local_fishing_hand = hand;
    }

    /// Eternal: loads the glint texture from the resource packs and binds
    /// it for the item pipelines; without one, nothing glints.
    pub(super) fn reload_glint(&mut self, resources: &dyn ResourceManager) {
        let device = &self.ctx.device;
        let id = eternal_resources::assets::AssetId::parse("minecraft:misc/enchanted_glint_item")
            .resource_id("textures", ".png")
            .ok();
        let pixels = id.and_then(|id| util::load_asset_png(resources, &id));
        let texture = pixels.map(|(pixels, width, height)| {
            util::create_sampled_texture(device, "enchanted_glint", &pixels, width, height)
        });
        let handle = texture.as_ref().map(rhi::backend::Texture::handle);
        self.item_entity_pipeline.set_glint_texture(device, handle);
        self.held_item_pipeline.set_glint_texture(device, handle);
        self.gui_item_pipeline.set_glint_texture(device, handle);
        if let Some(old) = std::mem::replace(&mut self.glint_texture, texture) {
            old.destroy(device);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_splash(
        ctx: &rhi::backend::Context,
        swapchain: &rhi::backend::Swapchain,
        frames: &mut rhi::backend::Frames,
        menu: &mut MenuOverlayPipeline,
        sw: f32,
        sh: f32,
        progress: f32,
        status: &str,
    ) -> Result<bool, RendererError> {
        let elements = splash_elements(sw, sh, progress, status);
        let mesh = menu.prepare_mesh(&elements, &HashMap::new());

        frames.wait(&ctx.device)?;
        // Eternal: an out-of-date swapchain is the caller's to rebuild
        // (`Ok(false)`); it only was on a resize, so a monitor or mode
        // change froze the splash.
        let image_index = match frames.acquire(&ctx.device, swapchain)? {
            rhi::Acquired::Image { index, .. } => index,
            rhi::Acquired::OutOfDate => return Ok(false),
        };
        let encoder = frames.begin(&ctx.device)?;
        let frame = frames.index();
        // Eternal: anything a growth retires goes once the splash frame is
        // idle.
        let mut retired = util::Retired::default();
        menu.flush_glyph_uploads(&ctx.device, &encoder, frame, &mut retired);

        let mut pass = encoder.begin_render_pass(
            &ctx.device,
            &swapchain.pass(image_index, rhi::LoadOp::Clear([0.0, 0.0, 0.0, 1.0])),
        );
        menu.draw_prepared(&ctx.device, &mut pass, frame, sw, sh, mesh, 0);
        pass.end();
        swapchain.ready_to_present(&encoder, image_index);
        let presented = frames.submit_and_present(encoder, ctx, swapchain, image_index)?;
        ctx.device.wait_idle();
        retired.destroy_all(&ctx.device);

        Ok(!matches!(presented, rhi::Presented::OutOfDate))
    }

    pub fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 {
            return;
        }
        self.width = new_size.width;
        self.height = new_size.height;
        self.swapchain_dirty = true;
        self.camera
            .set_aspect_ratio(new_size.width as f32 / new_size.height as f32);
    }

    /// Stops rendering while the app is in the background, dropping the
    /// surface and swapchain unless they outlive it, but keeping the device
    /// and every other resource.
    pub fn suspend(&mut self) {
        self.ctx.device.wait_idle();
        // Eternal: an offscreen frame's targets go with the surface.
        self.swapchain.end_offscreen(&self.ctx.device);
        if !KEEPS_SURFACE_WHEN_SUSPENDED {
            self.swapchain.release_surface(&self.ctx);
            self.ctx.destroy_surface();
        }
        self.suspended = true;
    }

    /// Picks up rendering again, rebuilding the surface and swapchain if
    /// `suspend` dropped them.
    pub fn resume(&mut self, window: &Window) -> Result<(), RendererError> {
        if !self.suspended {
            return Ok(());
        }
        if KEEPS_SURFACE_WHEN_SUSPENDED {
            self.suspended = false;
            return Ok(());
        }
        self.ctx.recreate_surface(window)?;
        self.suspended = false;
        self.recreate_swapchain()
    }

    /// Eternal: Render Scale (percent) and Upscale Sharpening, from the
    /// settings.
    pub fn set_render_scale(&mut self, percent: u32, sharpen: bool) {
        self.upscale_sharpening = sharpen;
        if self.render_scale == percent {
            return;
        }
        self.render_scale = percent;
        if percent == 100 {
            // Its image and depth are no longer drawn into.
            self.swapchain.drop_scaled(&self.ctx.device);
            if let Some(distant) = &mut self.distant {
                distant.pipeline.drop_targets(&self.ctx.device);
            }
        }
    }

    /// Eternal: sends the world's drawing into Render Scale's image when it
    /// is not at 100%; whether it did.
    pub(super) fn begin_scaled_world(&mut self, encoder: &rhi::backend::CommandEncoder) -> bool {
        if self.render_scale == 100 || self.swapchain.is_offscreen() {
            return false;
        }
        let target = world_scale::scaled_extent(self.swapchain.extent, self.render_scale);
        match self.swapchain.ensure_scaled(&self.ctx.device, target) {
            Ok(made) => {
                if made {
                    if let Some(world) = self.swapchain.scaled_texture() {
                        self.world_scaler.bind(&self.ctx.device, world);
                    }
                    // Its targets read the depth that was swapped.
                    if let Some(distant) = &mut self.distant {
                        distant.pipeline.drop_targets(&self.ctx.device);
                    }
                }
            }
            Err(error) => {
                tracing::error!("Render Scale image failed: {error}");
                self.render_scale = 100;
                return false;
            }
        }
        self.swapchain.scaled_to_attachment(encoder);
        self.swapchain.enter_scaled()
    }

    pub fn set_vsync(&mut self, vsync: eternal_rhi::vsync_mode::VsyncMode) {
        if self.vsync != vsync {
            self.vsync = vsync;
            self.swapchain_dirty = true;
        }
    }

    /// Under FIFO, blocks until at most one frame is queued for display so the
    /// next frame's input isn't sampled ahead of a full queue.
    pub fn pace_frame(&mut self) {
        // Bounded so a minimized/occluded window can't stall the loop.
        const PACE_TIMEOUT_NS: u64 = 100_000_000;

        self.last_timings.pace_ms = 0.0;
        // Eternal: Reflex or Anti-Lag, in every present mode.
        if !self.suspended && !self.swapchain_dirty && !self.swapchain.is_offscreen() {
            self.frames
                .low_latency_input(&self.ctx.device, &self.swapchain);
        }
        if self.suspended || self.swapchain_dirty || !self.swapchain.is_fifo() {
            return;
        }
        let t_pace = std::time::Instant::now();
        self.swapchain_dirty |= !self
            .frames
            .pace(&self.ctx, &self.swapchain, PACE_TIMEOUT_NS);
        self.last_timings.pace_ms = t_pace.elapsed().as_secs_f32() * 1000.0;
    }

    /// Reopens the frame's pass after an offscreen detour, keeping what it
    /// drew.
    pub fn set_menu_blur_radius(&mut self, radius: u8) {
        self.menu_blur_radius = radius;
    }

    /// Eternal: the GUI scale and world time a resource pack's core shaders
    /// read, set each frame before drawing (`game_time` in ticks; 0 with no
    /// world).
    pub fn set_core_gui(&mut self, gui_scale: f32, game_time: i64) {
        let camera = self.camera_render_position();
        let block = camera.floor();
        self.menu_pipeline
            .set_core_gui(pipelines::menu_overlay::CoreGuiFrame {
                gui_scale,
                // Vanilla `GameTime`: the tick within the day, as a fraction.
                game_time: game_time.rem_euclid(24000) as f32 / 24000.0,
                menu_blur_radius: i32::from(self.menu_blur_radius),
                camera_block: [block.x as i32, block.y as i32, block.z as i32],
                camera_offset: (block - camera).as_vec3().to_array(),
            });
    }

    /// Eternal: whether the cull's counts are read back (F3, harness report).
    pub fn set_cull_stats(&mut self, wanted: bool) {
        self.chunk_buffers.set_cull_stats(wanted);
    }

    pub fn set_chunk_fade_ms(&mut self, fade_ms: u32) {
        self.chunk_buffers.set_fade_ms(fade_ms);
    }

    /// Vanilla `GuiRenderer.draw`: draws the elements before the first blur
    /// marker, then blurs the frame there (`processBlurEffect`). The blur is
    /// written back over the frame for `BlurBackground`, and only kept as the
    /// frosted panels' texture for `BlurBackdrop`. Returns the reopened pass
    /// and the next vertex base.
    pub(super) fn draw_until_blur(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        image_index: u32,
        frame: usize,
        mut pass: rhi::backend::RenderPassEncoder,
        pre_blur: Option<(MenuMesh, bool)>,
    ) -> (rhi::backend::RenderPassEncoder, u32) {
        let Some((mesh, in_place)) = pre_blur else {
            return (pass, 0);
        };
        let extent = self.swapchain.extent;
        let vbase = self.menu_pipeline.draw_prepared(
            &self.ctx.device,
            &mut pass,
            frame,
            extent.width as f32,
            extent.height as f32,
            mesh,
            0,
        );
        // Vanilla `extractBlurredBackground` skips a radius under 1.
        // Eternal: and a driver whose window can't be copied from draws
        // menus unblurred.
        if (!in_place || self.menu_blur_radius > 0) && self.swapchain.copyable() {
            pass.end();
            self.ensure_post_targets();
            self.post_effects.blur(
                &self.ctx.device,
                encoder,
                self.swapchain.image(image_index),
                self.menu_blur_radius,
            );
            pass = self.resume_frame_pass(encoder, image_index);
            if in_place {
                self.post_effects.finish(&mut pass);
            }
        }
        (pass, vbase)
    }

    /// Eternal: makes the post targets if they were freed, pointing the
    /// menus' blur slot at the new `main`. Before any blur or post effect.
    pub(super) fn ensure_post_targets(&mut self) {
        if self.post_effects.ensure_targets(&self.ctx.device) {
            self.point_menu_blur_slot();
        }
    }

    /// Eternal: the menus' blur slot at the post chains' `main`, or their
    /// placeholder while it is freed, mid-frame.
    pub(super) fn point_menu_blur_slot(&mut self) {
        self.menu_pipeline.set_blur_texture_retiring(
            &self.ctx.device,
            self.post_effects.blurred_texture(),
            self.post_effects.blurred_sampler(),
            &mut self.retired,
        );
    }

    pub(super) fn resume_frame_pass(
        &self,
        encoder: &rhi::backend::CommandEncoder,
        image_index: u32,
    ) -> rhi::backend::RenderPassEncoder {
        encoder.begin_render_pass(
            &self.ctx.device,
            &self.swapchain.pass(image_index, rhi::LoadOp::Load),
        )
    }

    /// Selects the shader pack at `path`, or turns packs off with `None`. The
    /// pack's programs compile on the next world frame.
    pub fn set_shader_pack(&mut self, path: Option<&std::path::Path>) -> Result<(), String> {
        if self.shader_pack_selected.as_deref() == path {
            return Ok(());
        }
        self.shader_pack_selected = path.map(std::path::Path::to_path_buf);
        self.pack_compile = None;
        // Eternal: only a pack reads the LabPBR atlases; the next atlas build
        // draws them only while one is selected.
        chunk::atlas::set_pbr_atlases(path.is_some());
        if let Some((_, Some(mut pack))) = self.shader_pack.take() {
            // Eternal: retired, not waited out.
            self.retired.defer(move |device| pack.destroy(device));
        }
        let Some(path) = path else {
            // Eternal: packs are off, so the LabPBR atlases (as large as the
            // colour atlas) go, after the retired pack that bound them.
            if let Some(pbr) = self.atlas.take_pbr() {
                self.retired.defer(move |device| {
                    for texture in pbr {
                        texture.destroy(device);
                    }
                });
            }
            return Ok(());
        };
        let pack = Arc::new(eternal_shaderpack::ShaderPack::open(path).map_err(|e| e.to_string())?);
        // Eternal: the overworld's programs compile now, on a worker, so they
        // are ready by the first world frame.
        self.pack_compile = Some(async_reload::PackCompile::spawn(
            Arc::clone(&pack),
            "minecraft:overworld",
        ));
        self.shader_pack = Some((pack, None));
        Ok(())
    }

    /// Eternal: forgets the selected pack so the next `set_shader_pack` opens
    /// it again, with the settings just saved.
    pub fn reload_shader_pack(&mut self) {
        tracing::info!("Shader pack reloading after a settings change");
        self.shader_pack_selected = None;
    }

    /// Sets what the shader pack reads about the player's surroundings.
    pub fn set_pack_world(&mut self, world: pipelines::shaderpack::PackWorld) {
        self.pack_world = world;
    }
}
