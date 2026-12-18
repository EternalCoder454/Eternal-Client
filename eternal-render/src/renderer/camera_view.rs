//! The swapchain, camera, view effects and frustum.

#[allow(unused_imports)]
use super::*;

impl Renderer {
    pub(super) fn recreate_swapchain(&mut self) -> Result<(), RendererError> {
        self.ctx.device.wait_idle();

        let old_targets = self.swapchain.targets();
        self.swapchain.rebuild(
            &self.ctx,
            &mut self.frames,
            self.width,
            self.height,
            self.vsync,
        )?;
        // Its targets read the old swapchain's depth.
        if let Some(distant) = &mut self.distant {
            distant.pipeline.drop_targets(&self.ctx.device);
        }

        // Adopt the swapchain's actual extent (may differ from the requested
        // window size, e.g. macOS fullscreen) so the viewport, menu layout,
        // blur, and camera aspect all agree — otherwise the image
        // stretches/letterboxes.
        self.width = self.swapchain.extent.width;
        self.height = self.swapchain.extent.height;
        self.camera
            .set_aspect_ratio(self.width as f32 / self.height as f32);

        // Pipelines name only their targets' formats, which a resize keeps.
        let targets = self.swapchain.targets();
        if targets != old_targets {
            self.chunk_pipeline.destroy(&self.ctx.device);
            self.chunk_pipeline =
                ChunkPipeline::new(&self.ctx.device, targets, &self.atlas, &self.lightmap);
            if let Some(distant) = &mut self.distant {
                distant.pipeline.rebuild(&self.ctx.device, targets);
            }

            self.hand_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.block_overlay_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.block_outline_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.sky_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.panorama_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.menu_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.skin_preview
                .recreate_pipeline(&self.ctx.device, targets);
            self.book_preview
                .recreate_pipeline(&self.ctx.device, targets);
            self.entity_renderer
                .recreate_pipeline(&self.ctx.device, targets);
            self.entity_outline
                .recreate_pipeline(&self.ctx.device, targets);
            self.world_scaler
                .recreate_pipeline(&self.ctx.device, targets);
            self.post_effects
                .recreate_pipeline(&self.ctx.device, targets);
            self.entity_shadow_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.block_entity_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.item_entity_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.held_item_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.weather_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.world_border_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.custom_geometry_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.map_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.particle_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.world_text_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.cloud_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.chunk_border_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
            self.hitbox_pipeline
                .recreate_pipeline(&self.ctx.device, targets);
        }
        self.entity_outline
            .resize(&self.ctx.device, self.swapchain.extent);
        self.post_effects
            .resize(&self.ctx.device, self.swapchain.extent);
        if let Some((_, slot)) = &mut self.shader_pack
            && let Some(pack) = slot
        {
            if targets == old_targets {
                pack.resize(&self.ctx.device, self.swapchain.extent);
            } else {
                // The final pass draws into the swapchain's format.
                pack.destroy(&self.ctx.device);
                *slot = None;
            }
        }
        self.menu_pipeline.set_blur_texture(
            &self.ctx.device,
            self.post_effects.blurred_texture(),
            self.post_effects.blurred_sampler(),
        );

        self.swapchain_dirty = false;
        Ok(())
    }

    pub fn screen_width(&self) -> u32 {
        self.width
    }

    pub fn screen_height(&self) -> u32 {
        self.height
    }

    #[inline]
    pub const fn last_timings(&self) -> &RenderTimings {
        &self.last_timings
    }

    pub(super) fn gpu_stamp(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        what: &'static str,
    ) {
        // Eternal: the CPU time recording the pass took, for the slow-frame
        // log, at the same points as the GPU's.
        eternal_core::slow_frames::lap_render(what);
        if let Some(timer) = &mut self.gpu_timer {
            timer.stamp(encoder, frame, what);
        }
    }

    pub fn update_camera(
        &mut self,
        input: &mut dyn camera::LookInput,
        dt: f32,
        sensitivity: f32,
        invert_x: bool,
        invert_y: bool,
    ) {
        self.camera
            .update_look(input, dt, sensitivity, invert_x, invert_y);
    }

    /// Eternal: the plugins' view changes (zoom), from `PluginHost::view`.
    pub fn set_plugin_view(&mut self, view: eternal_plugin_api::ViewTweaks) {
        self.camera.plugin_view = camera::PluginView {
            fov_scale: view.fov_scale,
            hand_fov_scale: view.hand_fov_scale,
            look_scale: view.look_scale,
            smooth_camera: view.smooth_camera,
            bob_scale: view.bob_scale,
        };
    }

    pub fn sync_camera_pos(&mut self, position: Position) {
        self.camera.sync_pos(position);
    }

    pub fn set_sleeping_camera_look(&mut self, yaw_deg: Option<f32>) {
        self.camera.set_sleeping_look(yaw_deg);
    }

    pub fn tick_texture_animations(&mut self) {
        self.atlas.tick_animations();
        // Eternal: custom animations.
        custom_anim::tick();
    }

    pub fn hold_texture_animations(&mut self) {
        self.atlas.hold_animations();
    }

    /// Redraws the lightmap with `info` on the next frame, as vanilla does
    /// once per tick.
    pub fn tick_lightmap(&mut self, info: LightmapInfo) {
        self.lightmap.tick(info);
    }

    pub fn set_entity_camera_look(&mut self, look_dir: Option<LookDirection>) {
        self.camera.set_entity_look(look_dir);
    }

    /// The spectator view effect the world frame runs, if any.
    pub fn set_post_effect(&mut self, effect: Option<PostEffect>) {
        self.post_effects.set(effect, &mut self.retired);
    }

    pub fn set_view_bob(&mut self, walk_dist: f32, bob: f32, enabled: bool) {
        self.camera.set_view_bob(walk_dist, bob, enabled);
    }

    pub fn set_hurt(&mut self, hurt_time: u8, hurt_dir: f32, damage_tilt_strength: f32) {
        self.camera
            .set_hurt(hurt_time, hurt_dir, damage_tilt_strength);
    }

    pub fn reset_camera(&mut self, position: Position, look_dir: LookDirection) {
        self.camera.reset(position, look_dir);
    }

    pub fn set_camera_look_dir(&mut self, look_dir: LookDirection) {
        self.camera.set_look_dir(look_dir);
    }

    /// The part of this tick's vehicle turn the view eases into this frame.
    pub fn set_camera_yaw_ease(&mut self, yaw_ease: f32) {
        self.camera.set_yaw_ease(yaw_ease);
    }

    pub fn set_top_down_radius(&mut self, radius_blocks: f32) {
        self.camera.frame_top_down(radius_blocks);
    }

    pub fn clear_top_down(&mut self) {
        self.camera.clear_top_down();
    }

    pub fn update_third_person_distance(
        &mut self,
        block_render: BlockRenderView<'_>,
        eye_pos: Position,
        chunks: &eternal_game::world::chunk::ChunkStore,
        max_distance: f32,
    ) {
        if self.camera.mode == camera::CameraMode::FirstPerson || self.camera.top_down().is_some() {
            return;
        }
        // Vanilla `Camera.getMaxZoom`: 8 rays from the eye's corners 0.1 out,
        // the camera stopping at the nearest hit, however close, against
        // visual shapes: collision shapes, but none for glass, panes, bars
        // and powder snow, which the camera passes through.
        let max = max_distance as f64;
        let fwd = self.camera.render_look_dir().as_vec().as_dvec3();
        let dir = if self.camera.mode == camera::CameraMode::ThirdPersonFront {
            fwd
        } else {
            -fwd
        };
        let eye: glam::DVec3 = eye_pos.into();
        let world = eternal_game::physics::collision::CollisionWorld::new(
            chunks,
            block_render.block_state_table(),
        );
        let ctx = eternal_world::block_shape::CollisionContext::EMPTY;
        let table = block_render.block_state_table();
        // Eternal: each state's answer is looked up once, and each cell read
        // once; a ray no longer than the nearest hit so far can't improve on
        // it.
        let mut passes: std::collections::HashMap<pomme_block::BlockState, bool> =
            std::collections::HashMap::new();
        let mut dist = max;
        for i in 0..8 {
            let corner = |bit: i32| f64::from((i >> bit & 1) * 2 - 1) * 0.1;
            let from = eye + dvec3(corner(0), corner(1), corner(2));
            // The corner sits at most 0.1 * sqrt(3) from the eye.
            let to = from + dir * (dist + 0.2).min(max);
            let hit = eternal_game::physics::collision::traverse_blocks(from, to, |pos| {
                let state = chunks.get_block_state(pos.x, pos.y, pos.z);
                let see_through = *passes
                    .entry(state)
                    .or_insert_with(|| camera_passes_through(table.block_state_data(state).id()));
                if see_through {
                    return None;
                }
                let boxes: Vec<_> = world
                    .block_boxes_of(state, pos, &ctx)
                    .iter()
                    .map(|b| [b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z])
                    .collect();
                eternal_game::player::interaction::clip_shape(from, to, glam::DVec3::ZERO, &boxes)
                    .map(|(hit, _)| hit)
            });
            if let Some(hit) = hit {
                dist = dist.min(hit.distance(eye));
            }
        }
        // Eternal: in by the 0.05 the near plane sits past vanilla's, so it
        // stays out of the wall.
        self.camera.third_person_dist = (dist - 0.05).max(0.0) as f32;
    }

    pub fn update_fov_mod(&mut self, modifier: f32) {
        self.camera.update_fov_modifier(modifier);
    }

    pub fn set_fluid_fov_factor(&mut self, factor: f32) {
        self.camera.set_fluid_fov_factor(factor);
    }

    pub fn set_death_time(&mut self, death_time: f32) {
        self.camera.set_death_time(death_time);
    }

    pub fn set_render_partial_tick(&mut self, partial_tick: f32) {
        self.camera.set_render_partial_tick(partial_tick);
    }

    pub fn set_base_fov(&mut self, degrees: f32) {
        self.camera.base_fov_degrees = degrees;
    }

    pub fn camera_look_dir(&self) -> LookDirection {
        self.camera.look_dir
    }

    /// Rotation-only view-projection for the locator bar's waypoint pitch test.
    pub fn locator_projection(&self) -> glam::Mat4 {
        self.camera.view_rotation_projection()
    }

    /// Effective camera (yaw, pitch) in degrees, mirrored-view adjusted.
    pub fn camera_effective_look_deg(&self) -> (f32, f32) {
        self.camera.effective_look_deg()
    }

    pub fn camera_fov_degrees(&self) -> f32 {
        self.camera.fov_degrees()
    }

    pub fn camera_pivot_position(&self) -> Position {
        self.camera.position
    }

    /// Camera position used for rendering (eye plus any third-person offset).
    pub fn camera_render_position(&self) -> glam::DVec3 {
        *self.camera.position + self.camera.third_person_offset().as_dvec3()
    }

    /// `CameraRenderState.orientation`.
    pub fn camera_orientation(&self) -> glam::Mat3 {
        self.camera.orientation()
    }

    pub fn camera_rotation_deg(&self) -> (f32, f32) {
        self.camera.rotation_deg()
    }

    /// The render anchor (camera block position); world-space data uploaded
    /// to the GPU is rebased against this in f64 first (see `Camera::anchor`).
    pub fn camera_anchor(&self) -> glam::DVec3 {
        self.camera.anchor()
    }

    /// Six normalized frustum planes (camera-relative, same convention as the
    /// GPU cull), for CPU-side visibility classification of
    /// mesh-scheduling.
    pub fn frustum_planes(&self) -> [[f32; 4]; 6] {
        self.camera.frustum_planes()
    }

    /// Frustum planes widened by `extra_radians` of FOV, for the tier-1 margin.
    pub fn frustum_planes_dilated(&self, extra_radians: f32) -> [[f32; 4]; 6] {
        self.camera.frustum_planes_dilated(extra_radians)
    }

    pub fn cycle_camera_mode(&mut self) {
        self.camera.mode = self.camera.mode.cycle();
    }

    /// Eternal: the pack's random entity texture rules, when on and any.
    pub fn entity_texture_rules(&self) -> Option<Arc<optifine_entity::KindRules>> {
        self.entity_renderer.entity_texture_rules().cloned()
    }

    pub fn is_first_person(&self) -> bool {
        self.camera.mode == camera::CameraMode::FirstPerson
    }

    /// Eternal: whether a detached camera was pulled in so close (backed
    /// against a wall) that it would sit inside the player's own head, so
    /// their model is left out rather than drawn from the inside.
    pub fn camera_in_player_head(&self) -> bool {
        !self.is_first_person()
            && self.camera.top_down().is_none()
            && self.camera.third_person_dist < 0.45
    }

    pub fn gpu_name(&self) -> &str {
        &self.ctx.gpu_name
    }

    pub fn api_version(&self) -> &str {
        &self.ctx.api_version
    }

    /// Eternal: the GPU's maker, for the F3 screen, with the GPU profile's
    /// paths (`AMD · SAM · Anti-Lag`).
    pub fn gpu_vendor(&self) -> &str {
        &self.ctx.gpu_vendor_line
    }
}
