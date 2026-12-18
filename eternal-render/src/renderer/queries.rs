//! GPU info, chunk and distant terrain state, screenshots and pack block ids.

#[allow(unused_imports)]
use super::*;

impl Renderer {
    /// Eternal: device memory in use and in all, in bytes, for the F3
    /// screen: the driver's budget where it reports one.
    /// Eternal: with `ETERNAL_GPU_REPORT` set to a file, writes the live GPU
    /// allocations by name there every few seconds (test builds).
    #[cfg(feature = "test-harness")]
    pub fn write_gpu_report_if_asked(&self) -> bool {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let Some(path) = std::env::var_os("ETERNAL_GPU_REPORT") else {
            return false;
        };
        let mut last = LAST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if last.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
            return false;
        }
        *last = Some(Instant::now());
        let (summary, capacity) = self.ctx.device.allocation_summary();
        let mib = |b: u64| b as f64 / (1024.0 * 1024.0);
        let mut out = format!(
            "capacity {:.1} MiB, allocated {:.1} MiB\n",
            mib(capacity),
            mib(summary.iter().map(|s| s.1).sum())
        );
        for (name, bytes, count) in summary.iter().take(40) {
            out.push_str(&format!("{:9.2} MiB  {count:5}  {name}\n", mib(*bytes)));
        }
        out.push_str("blocks: type heap size used largest\n");
        for (kind, heap, size, used, largest) in self.ctx.device.block_usage() {
            out.push_str(&format!(
                "  {kind:2} {heap} {:8.2} {:8.2}  {largest}\n",
                mib(size),
                mib(used)
            ));
        }
        std::fs::write(path, out).ok();
        true
    }

    /// Eternal: live video memory by allocation name, largest first, for
    /// F3. Walks every allocation, so callers read it at most once a second.
    pub fn vram_by_name(&self, count: usize) -> Vec<(String, u64)> {
        let (summary, _) = self.ctx.device.allocation_summary();
        summary
            .into_iter()
            .take(count)
            .map(|(name, bytes, _)| (name, bytes))
            .collect()
    }

    /// Video memory: what the game uses, what the driver lets it use (the
    /// card's memory less what other programs hold), and the card's size.
    pub fn vram(&self) -> Option<(u64, u64, u64)> {
        let location = rhi::MemoryLocation::Device;
        let card = self.ctx.device.memory_bytes(location);
        match self.ctx.device.memory_budget(location) {
            Some(budget) => Some((budget.usage, budget.budget, card)),
            None => Some((0, card, card)).filter(|&(_, t, _)| t > 0),
        }
    }

    pub fn present_mode(&self) -> Option<rhi::PresentMode> {
        self.swapchain.present_mode()
    }

    pub fn loaded_chunk_count(&self) -> u32 {
        self.chunk_buffers.chunk_count()
    }

    /// See [`ChunkBufferStore::slice_overlap`].
    #[cfg(feature = "test-harness")]
    pub fn chunk_slice_overlap(&self) -> Option<String> {
        self.chunk_buffers.slice_overlap()
    }

    /// See [`ChunkBufferStore::evicted`].
    #[cfg(feature = "test-harness")]
    pub fn chunk_arenas_evicted(&self) -> Result<(), String> {
        self.chunk_buffers.evicted()
    }

    /// See [`ChunkBufferStore::shows_block_entities`].
    /// Whether the occlusion walk hides every section `info`'s box touches,
    /// padded a block for animation; sections below `min_section_y` count as
    /// hidden only if all others are.
    pub fn entity_occluded(
        &self,
        info: &pipelines::entity_renderer::EntityRenderInfo,
        min_section_y: i32,
    ) -> bool {
        let (lo, hi) = pipelines::entity_renderer::culling_box(info);
        // A block's pad for animation.
        self.box_occluded(lo - glam::DVec3::ONE, hi + glam::DVec3::ONE, min_section_y)
    }

    /// Eternal: whether the occlusion walk reaches none of the sections the
    /// box `lo..hi` touches, so terrain hides all of it.
    pub fn box_occluded(&self, lo: glam::DVec3, hi: glam::DVec3, min_section_y: i32) -> bool {
        let section = |v: f64| (v.floor() as i32) >> 4;
        for cx in section(lo.x)..=section(hi.x) {
            for cz in section(lo.z)..=section(hi.z) {
                let Some(mask) = self.chunk_visibility.get(&ChunkPos::new(cx, cz)) else {
                    // A column the walk has no mask for counts as visible.
                    return false;
                };
                for sy in section(lo.y)..=section(hi.y) {
                    let index = sy - min_section_y;
                    if !(0..32).contains(&index) || mask & (1 << index) != 0 {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub fn chunk_section_shows_block_entities(&self, pos: ChunkPos, section: i32) -> bool {
        self.chunk_buffers.shows_block_entities(pos, section)
    }

    /// See [`ChunkBufferStore::starved_column`].
    #[cfg(feature = "test-harness")]
    pub fn starved_chunk_column(&self) -> Option<eternal_world::position::ChunkPos> {
        self.chunk_buffers.starved_column(&self.ctx.device)
    }

    /// See [`ChunkBufferStore::compacting`].
    #[cfg(feature = "test-harness")]
    pub fn chunk_arenas_compacting(&self) -> bool {
        self.chunk_buffers.compacting()
    }

    /// See [`ChunkBufferStore::set_arena_limits`].
    #[cfg(feature = "test-harness")]
    pub fn set_chunk_arena_limits(&mut self, vertices: u32, max: usize) -> bool {
        self.wait_for_all_frames();
        self.chunk_buffers
            .set_arena_limits(&self.ctx.device, vertices, max)
    }

    /// Sections actually drawn after frustum culling (lags a few frames). The
    /// graph's occluded sections are omitted before the cull, so this also
    /// drops when occlusion hides geometry — useful for the F3 overlay.
    pub fn sections_drawn(&self) -> u32 {
        self.chunk_buffers.sections_drawn()
    }

    /// Push the CPU visibility graph's per-column visible-section masks to the
    /// chunk buffer store, which omits occluded sections from the GPU cull,
    /// and to the distant bounds, which follow what it draws.
    pub fn set_chunk_visibility(&mut self, vis: Arc<ChunkMasks>) {
        if let Some(distant) = &mut self.distant {
            distant.buffers.set_visibility(&self.ctx.device, &vis);
        }
        self.chunk_visibility = vis.clone();
        self.chunk_buffers.set_chunk_visibility(vis);
    }

    /// Arm a vanilla F2 screenshot; captured on the next presented frame.
    ///
    /// Eternal: drawn at 4K ([`BIG_SCREENSHOT`]) when the window is smaller:
    /// the frame draws offscreen at that size, from now so the frame's UI is
    /// laid out for it, and the size comes back once it's submitted.
    pub fn request_screenshot(&mut self) {
        self.screenshot.arm();
        let [width, height] = BIG_SCREENSHOT;
        if self.suspended
            || self.swapchain_dirty
            || self.swapchain.is_offscreen()
            || (self.width >= width && self.height >= height)
        {
            return;
        }
        self.ctx.device.wait_idle();
        match self
            .swapchain
            .begin_offscreen(&self.ctx.device, rhi::Extent { width, height })
        {
            Ok(()) => self.adopt_frame_size(),
            Err(error) => tracing::warn!("4K screenshot fell back to the window's size: {error}"),
        }
    }

    /// Eternal: after the offscreen screenshot frame is submitted, draws at
    /// the window's size again.
    pub(super) fn end_big_screenshot(&mut self) {
        if !self.swapchain.is_offscreen() || self.screenshot.armed() {
            return;
        }
        self.ctx.device.wait_idle();
        self.swapchain.end_offscreen(&self.ctx.device);
        self.adopt_frame_size();
    }

    /// Eternal: the size-bound targets and the camera follow the swapchain's
    /// extent (the window's, or an offscreen frame's), as
    /// [`Self::recreate_swapchain`] sets them after a resize.
    pub(super) fn adopt_frame_size(&mut self) {
        let extent = self.swapchain.extent;
        self.width = extent.width;
        self.height = extent.height;
        self.camera
            .set_aspect_ratio(self.width as f32 / self.height as f32);
        if let Some(distant) = &mut self.distant {
            distant.pipeline.drop_targets(&self.ctx.device);
        }
        self.entity_outline.resize(&self.ctx.device, extent);
        self.post_effects.resize(&self.ctx.device, extent);
        if let Some((_, Some(pack))) = &mut self.shader_pack {
            pack.resize(&self.ctx.device, extent);
        }
        self.menu_pipeline.set_blur_texture(
            &self.ctx.device,
            self.post_effects.blurred_texture(),
            self.post_effects.blurred_sampler(),
        );
    }

    /// Eternal: a world's `icon.png` from the next frame (vanilla
    /// `GameRenderer.tryTakeScreenshotIfNeeded`), at the window's size.
    pub fn request_world_icon(&mut self, path: std::path::PathBuf) {
        self.screenshot.arm_icon(path);
    }

    /// [`Renderer::request_screenshot`], saved to `path`.
    #[cfg(feature = "test-harness")]
    pub fn request_screenshot_to(&mut self, path: std::path::PathBuf) {
        self.screenshot.arm_to(path);
    }

    /// Drain finished screenshots: `Ok(relative filename)` or `Err(message)`.
    /// The caller turns each into a chat line.
    pub fn take_screenshot_messages(&mut self) -> Vec<Result<String, String>> {
        self.screenshot.drain_results()
    }

    /// A screenshot capture or encode is still in flight.
    pub fn screenshot_saving(&self) -> bool {
        self.screenshot.saving()
    }

    pub fn wait_for_all_frames(&self) {
        self.frames.wait_all(&self.ctx.device);
    }

    /// Upload as many of a batch of chunk meshes as fit the frame's staging
    /// buffer, in a single coalesced transfer.
    pub fn upload_chunk_meshes(&mut self, meshes: &[ChunkMeshData]) -> chunk::buffer::ChunkUploads {
        self.chunk_buffers.set_eye(self.camera_render_position());
        self.chunk_buffers.upload_batch(&self.ctx.device, meshes)
    }

    pub fn remove_chunk_mesh(&mut self, pos: &ChunkPos) {
        self.chunk_buffers.remove(pos);
    }

    pub fn clear_chunk_meshes(&mut self) {
        self.wait_for_all_frames();
        self.chunk_buffers.clear();
    }

    /// Newly meshed distant terrain sections
    /// ([`distant::gpu::DistantBuffers::upload`]).
    pub fn upload_distant(
        &mut self,
        updates: impl IntoIterator<Item = distant::worker::DistantUpdate>,
    ) {
        if let Some(distant) = &mut self.distant {
            distant.buffers.upload(updates);
        }
    }

    /// The distant sections the last frame's traversal asked for, and those
    /// it dropped ([`distant::gpu::DistantBuffers::take_requests`]).
    pub fn take_distant_requests(
        &mut self,
    ) -> (
        Vec<distant::section::SectionKey>,
        Vec<distant::section::SectionKey>,
    ) {
        self.distant
            .as_mut()
            .map(|distant| distant.buffers.take_requests())
            .unwrap_or_default()
    }

    /// Where distant terrain draws from and how far; `None` for not at all,
    /// which frees its GPU state until it next draws.
    pub fn set_distant_view(&mut self, view: Option<distant::gpu::View>) {
        let Some(view) = view else {
            if self.distant.is_some() {
                self.wait_for_all_frames();
                self.destroy_distant();
            }
            return;
        };
        let distant = match self.distant.take() {
            Some(distant) => distant,
            None => self.create_distant(),
        };
        self.distant.insert(distant).buffers.set_view(Some(view));
    }

    pub(super) fn create_distant(&self) -> Distant {
        let device = &self.ctx.device;
        let mut buffers = distant::gpu::DistantBuffers::new(device, self.ctx.indirect_draw);
        let pipeline = pipelines::distant::DistantPipeline::new(
            device,
            self.swapchain.targets(),
            &self.lightmap,
            &buffers,
            self.ctx.indirect_draw.fragment_stores,
        );
        for (&pos, &(sections, min_section)) in &self.distant_columns {
            buffers.set_column_sections(device, pos, sections, min_section);
        }
        buffers.set_visibility(device, &self.chunk_visibility);
        Distant { buffers, pipeline }
    }

    pub(super) fn destroy_distant(&mut self) {
        if let Some(mut distant) = self.distant.take() {
            distant.buffers.destroy(&self.ctx.device);
            distant.pipeline.destroy(&self.ctx.device);
        }
    }

    /// Which of column `pos`'s sections draw (a bit per section from
    /// `min_section` up), where distant terrain gives way to them.
    pub fn set_distant_column_sections(&mut self, pos: ChunkPos, sections: u32, min_section: i32) {
        if sections == 0 {
            self.distant_columns.remove(&pos);
        } else {
            self.distant_columns.insert(pos, (sections, min_section));
        }
        if let Some(distant) = &mut self.distant {
            distant
                .buffers
                .set_column_sections(&self.ctx.device, pos, sections, min_section);
        }
    }

    /// Drops all distant terrain and forgets every loaded chunk, for a new
    /// level.
    pub fn reset_distant(&mut self) {
        self.distant_columns.clear();
        if let Some(distant) = &mut self.distant {
            self.frames.wait_all(&self.ctx.device);
            distant.buffers.clear();
            distant.buffers.clear_bounds();
        }
    }

    /// Whether distant terrain is uploaded at block column `x`/`z`.
    #[cfg(feature = "test-harness")]
    pub fn has_distant_column(&self, x: i32, z: i32) -> bool {
        self.distant
            .as_ref()
            .is_some_and(|distant| distant.buffers.has_column(x, z))
    }

    /// Pages in the grayscale glyph atlas.
    #[cfg(feature = "test-harness")]
    pub fn font_atlas_layers(&self) -> u32 {
        self.menu_pipeline.font_atlas_layers()
    }

    /// Whether distant terrain can draw: on the vanilla terrain path, or
    /// (Eternal) through a shader pack's `dh_terrain`. Its GPU state is only
    /// worth holding while it can.
    pub fn distant_terrain_path(&self) -> bool {
        match &self.shader_pack {
            None => true,
            Some((_, built)) => built.as_ref().is_some_and(|p| p.has_distant()),
        }
    }

    /// Whether distant terrain out to `chunks` draws this frame: on, the
    /// vanilla terrain path drawing, and not the top-down benchmark view.
    pub(super) fn distant_draws(&self, chunks: u32) -> bool {
        chunks > 0
            && self.distant.is_some()
            && self.distant_terrain_path()
            && self.camera.top_down().is_none()
    }

    /// The render distance the fog bands use, in chunks, and the scale of
    /// the ambient haze: pushed out to distant terrain's distance while it
    /// draws, so real chunks run into it without a wall of fog.
    pub(super) fn distant_fog(&self, render_distance: u32, distant_terrain: u32) -> (u32, f32) {
        if !self.distant_draws(distant_terrain) {
            return (render_distance, 1.0);
        }
        let blocks = (distant_terrain * 16) as f32;
        (
            render_distance.max(distant_terrain),
            (blocks / AMBIENT_HAZE_END).max(1.0),
        )
    }

    /// Eternal: whether a shader pack is on, whose shadow pass draws what
    /// the camera can't see.
    pub fn shader_pack_on(&self) -> bool {
        self.shader_pack.is_some()
    }

    /// The block ids to mesh terrain for: the shader pack's while one can
    /// draw the world, else none for vanilla.
    pub fn pack_block_ids(&self) -> Option<Arc<eternal_shaderpack::block_ids::BlockIds>> {
        self.shader_pack
            .as_ref()
            .filter(|_| self.camera.top_down().is_none())
            .map(|(pack, _)| Arc::clone(&pack.block_ids))
    }

    /// Eternal: the shader pack's `mc_Entity` of every block state
    /// ([`PackBlockIds`](crate::shaderpack::block_ids::PackBlockIds)) and the
    /// dimension's up-face shade, which its terrain shaders look up by each
    /// vertex's block: a pack turned on, switched or given new block tags
    /// meshes nothing again. Kept for a pack built later.
    pub fn set_pack_block_states(
        &mut self,
        states: Arc<crate::shaderpack::block_ids::PackBlockIds>,
    ) {
        if let Some((_, Some(runtime))) = &mut self.shader_pack {
            runtime.write_block_states(&self.ctx.device, &states);
        }
        self.pack_block_states = Some(states);
    }

    /// The block ids [`Self::set_pack_block_states`] last took the table
    /// from, to tell when the pack or its world changes.
    pub fn pack_block_states_source(
        &self,
    ) -> Option<&Arc<crate::shaderpack::block_ids::PackBlockIds>> {
        self.pack_block_states.as_ref()
    }

    pub fn render_assets(&self) -> &BlockRenderAssets {
        &self.render_assets
    }

    /// Eternal: the F3+B hitbox lines for this frame; empty clears them.
    pub fn set_hitbox_lines(&mut self, lines: &[eternal_game::entity::hitbox_debug::Line]) {
        let eye = self.camera_render_position();
        self.hitbox_pipeline.set_world_lines(lines, eye);
    }

    pub fn update_chunk_borders(&mut self, min_y: i32, max_y: i32) {
        self.chunk_border_pipeline.update_lines(
            *self.camera.position,
            self.camera_render_position(),
            min_y,
            max_y,
        );
    }
}
