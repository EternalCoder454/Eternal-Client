use std::collections::{HashMap, HashSet};

use eternal_game::world::block::model::DisplayTransform;
use eternal_terrain::chunk::atlas::TextureAtlas;
use eternal_terrain::chunk::block_lighter::UNLIT_LANE;
use glam::camera::rh::proj;
use glam::{Mat3, Mat4, Vec3};

use crate::renderer::camera::CameraUniform;
use crate::renderer::pipelines::item_entity::{
    self, ItemEntityPipeline, ItemMarks, ItemPipelineShared,
};
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, rhi, util};

pub struct GuiItemPipeline {
    pipeline: rhi::backend::RenderPipeline,
    shared: ItemPipelineShared,
    /// The atlas size each frame's camera buffer was last written for.
    camera_px: [Option<u32>; MAX_FRAMES_IN_FLIGHT],
    atlas_px: u32,
    /// Player heads' skins by head key, bound in the atlas's place while
    /// their head bakes, as vanilla draws a profiled head's skull with the
    /// player's skin.
    head_skins: HashMap<String, HeadSkin>,
    /// Eternal: foil icons' second draw.
    glint: super::item_glint::GlintPass,
}

struct HeadSkin {
    texture: rhi::backend::Texture,
    group: rhi::backend::BindGroup,
}

/// The player head mesh that samples a bound skin rather than the atlas.
pub const PLAYER_HEAD_SKIN_MESH: &str = "player_head#skin";

impl GuiItemPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        atlas_targets: rhi::backend::PipelineTargets,
        atlas_px: u32,
        atlas: &TextureAtlas,
        lightmap: &Lightmap,
    ) -> Self {
        let shared = ItemPipelineShared::new(device, atlas, lightmap, "gui_item");
        let pipeline = item_entity::create_pipeline_with_front_face(
            device,
            atlas_targets,
            shared.pipeline_layout,
            rhi::FrontFace::Cw,
        );
        let glint = super::item_glint::GlintPass::new(
            device,
            atlas_targets,
            &shared,
            rhi::FrontFace::Cw,
            false,
            atlas.size,
        );
        Self {
            pipeline,
            shared,
            camera_px: [None; MAX_FRAMES_IN_FLIGHT],
            atlas_px,
            head_skins: HashMap::new(),
            glint,
        }
    }

    /// Eternal: the glint texture, or none to draw no glint.
    pub fn set_glint_texture(
        &mut self,
        device: &rhi::backend::Device,
        texture: Option<rhi::backend::TextureHandle>,
    ) {
        self.glint.set_texture(device, &self.shared, texture);
    }

    /// Eternal: the glint over what [`Self::bake_to_slot`] or
    /// [`Self::bake_head_to_slot`] just baked for `item_name`; the pass is
    /// left bound as it was.
    #[allow(clippy::too_many_arguments)]
    pub fn bake_glint_to_slot(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        item_entity: &ItemEntityPipeline,
        slot_x_px: u32,
        slot_y_px: u32,
        slot_size_px: u32,
        item_name: &str,
        display: DisplayTransform,
    ) {
        let mesh = match item_name.strip_prefix(item_entity::HEAD_SKIN_ITEM_PREFIX) {
            Some(_) => item_entity.mesh_handle(PLAYER_HEAD_SKIN_MESH),
            None => item_entity.mesh_handle(item_name),
        };
        let Some((buffer, vertex_count)) = mesh.filter(|_| self.glint.ready()) else {
            return;
        };
        let size = slot_size_px as f32;
        let model = slot_model_matrix(slot_x_px as f32, slot_y_px as f32, size, size, display);
        let instance = self.shared.push_item(
            frame,
            &model,
            Mat3::IDENTITY,
            UNLIT_LANE,
            &[],
            self.glint.marks_for(item_name),
        );
        self.glint.bind(pass, &self.shared, frame);
        pass.set_vertex_buffer(0, buffer);
        pass.draw(vertex_count, 1, 0, instance);
        self.shared.bind(pass, frame, self.pipeline);
    }

    pub fn set_atlas_px(&mut self, atlas_px: u32) {
        self.atlas_px = atlas_px;
    }

    #[allow(dead_code)] // Eternal: the atlas's targets never change format.
    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        atlas_targets: rhi::backend::PipelineTargets,
    ) {
        self.pipeline.destroy(device);
        self.pipeline = item_entity::create_pipeline_with_front_face(
            device,
            atlas_targets,
            self.shared.pipeline_layout,
            rhi::FrontFace::Cw,
        );
        self.glint
            .recreate_pipeline(device, atlas_targets, &self.shared);
    }

    /// Brings `frame`'s camera buffer up to the current atlas size.
    fn write_atlas_ortho(&mut self, frame: usize) {
        if self.camera_px[frame] == Some(self.atlas_px) {
            return;
        }
        self.camera_px[frame] = Some(self.atlas_px);
        let atlas_px = self.atlas_px as f32;
        // Bottom/top swapped to Y-invert the projection (matches vanilla's
        // `invertY=true`).
        let view_proj =
            proj::directx::orthographic(0.0, atlas_px, atlas_px, 0.0, -10000.0, 10000.0);
        self.shared
            .update_camera(frame, &CameraUniform::with_view_proj(view_proj));
    }

    pub fn rebind_atlas(&mut self, device: &rhi::backend::Device, atlas: &TextureAtlas) {
        self.shared.rebind_atlas(device, atlas);
        self.glint.atlas_px = atlas.size;
    }

    /// Binds for `items` bakes with `colors` tints between them.
    pub fn bind_for_bake_pass(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        items: usize,
        colors: usize,
    ) {
        self.shared.begin_frame(device, frame, items, colors);
        self.write_atlas_ortho(frame);
        self.shared.bind(pass, frame, self.pipeline);
    }

    /// Records into a pass [`Self::bind_for_bake_pass`] has bound.
    #[allow(clippy::too_many_arguments)]
    pub fn bake_to_slot(
        &mut self,
        pass: &rhi::backend::RenderPassEncoder,
        frame: usize,
        item_entity: &ItemEntityPipeline,
        slot_x_px: u32,
        slot_y_px: u32,
        slot_size_px: u32,
        item_name: &str,
        display: DisplayTransform,
        item_tints: &[u32],
    ) {
        let Some((buffer, vertex_count)) = item_entity.mesh_handle(item_name) else {
            return;
        };

        let model = slot_model_matrix(
            slot_x_px as f32,
            slot_y_px as f32,
            slot_size_px as f32,
            slot_size_px as f32,
            display,
        );

        let instance = self.shared.push_item(
            frame,
            &model,
            Mat3::IDENTITY,
            UNLIT_LANE,
            item_tints,
            ItemMarks::default(),
        );
        pass.set_vertex_buffer(0, buffer);
        pass.draw(vertex_count, 1, 0, instance);
    }

    pub fn has_head_skin(&self, key: &str) -> bool {
        self.head_skins.contains_key(key)
    }

    /// Uploads the 64x64 skins of `heads` not held yet and frees the ones no
    /// longer among them.
    pub fn sync_head_skins<'a>(
        &mut self,
        device: &rhi::backend::Device,
        heads: impl IntoIterator<Item = (&'a str, &'a [u8])>,
        retired: &mut util::Retired,
        uploads: &mut util::TextureUploads,
    ) {
        let mut wanted = HashSet::new();
        for (key, pixels) in heads {
            wanted.insert(key);
            if !self.head_skins.contains_key(key) {
                // Eternal: filled on the next frame, without a GPU wait.
                let texture = uploads.create_sampled_texture(device, "head_skin", pixels, 64, 64);
                let group = self.shared.texture_group(device, texture.handle());
                self.head_skins
                    .insert(key.to_owned(), HeadSkin { texture, group });
            }
        }
        let dropped: Vec<HeadSkin> = self
            .head_skins
            .extract_if(|key, _| !wanted.contains(key.as_str()))
            .map(|(_, skin)| skin)
            .collect();
        // Eternal: freed once no frame in flight can still draw with them,
        // with no wait for the GPU to go idle.
        for skin in dropped {
            retired.retire(skin.texture, skin.group);
        }
    }

    /// [`Self::bake_to_slot`] for a player head drawn with the skin
    /// [`Self::sync_head_skins`] holds for `key`.
    #[allow(clippy::too_many_arguments)]
    pub fn bake_head_to_slot(
        &mut self,
        pass: &rhi::backend::RenderPassEncoder,
        frame: usize,
        item_entity: &ItemEntityPipeline,
        slot_x_px: u32,
        slot_y_px: u32,
        slot_size_px: u32,
        key: &str,
        display: DisplayTransform,
    ) {
        let Some(skin) = self.head_skins.get(key) else {
            return;
        };
        self.shared.bind_texture(pass, Some(skin.group));
        self.bake_to_slot(
            pass,
            frame,
            item_entity,
            slot_x_px,
            slot_y_px,
            slot_size_px,
            PLAYER_HEAD_SKIN_MESH,
            display,
            &[],
        );
        self.shared.bind_texture(pass, None);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        // Eternal: the renderer's drop has waited for the GPU.
        for (_, skin) in self.head_skins.drain() {
            skin.texture.destroy(device);
            skin.group.destroy(device);
        }
        self.glint.destroy(device);
        self.pipeline.destroy(device);
        self.shared.destroy(device);
    }
}

/// Eternal: how many slots per side the item's GUI icon covers, centered on
/// its own: 1 unless its GUI transform draws the model past the slot (a
/// server's 2x2 button made of one item scaled up and shifted, Minehut's).
/// Vanilla draws GUI items unclipped, so it spills onto the slots around.
/// Measured on the model's `[-0.5, 0.5]` cube; half a pixel of overhang
/// still counts as inside.
pub fn icon_span(display: DisplayTransform) -> u32 {
    let matrix = display.to_matrix();
    let mut reach = 0.0f32;
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 == 0 { -0.5 } else { 0.5 },
            if i & 2 == 0 { -0.5 } else { 0.5 },
            if i & 4 == 0 { -0.5 } else { 0.5 },
        );
        let p = matrix.transform_point3(corner);
        reach = reach.max(p.x.abs()).max(p.y.abs());
    }
    if !reach.is_finite() || reach <= 0.5 + 1.0 / 32.0 {
        return 1;
    }
    let beyond = (reach - 0.5).ceil() as u32;
    (2 * beyond + 1).min(super::gui_item_atlas::MAX_SPAN)
}

fn slot_model_matrix(x: f32, y: f32, w: f32, h: f32, display: DisplayTransform) -> Mat4 {
    let depth_scale = w.max(h);
    // Vertices are pre-centered to `[-0.5, +0.5]` by `build_item_mesh`, so no
    // T(-0.5) here.
    Mat4::from_translation(Vec3::new(x + w * 0.5, y + h * 0.5, 0.0))
        * Mat4::from_scale(Vec3::new(w, -h, depth_scale))
        * display.to_matrix()
}
