//! Eternal: the enchantment glint, which Pomme didn't draw. Vanilla draws a
//! foil item's mesh a second time in a glint render type: the scrolling
//! `misc/enchanted_glint_item` texture, added (`SRC_COLOR, ONE`) where the
//! item's own depth is, unlit. Each item pipeline holds a [`GlintPass`] for
//! its targets; the scroll and strength ride in the instance's overlay.

use std::sync::OnceLock;
use std::time::Instant;

use pomme_item::ItemStackData;
use pomme_item::components::{EnchantmentGlintOverride, Enchantments};

use super::item_entity::{ItemMarks, ItemPipelineShared};
use crate::renderer::{rhi, shader};

/// Vanilla `Options.glintSpeed` and `glintStrength` defaults.
const GLINT_SPEED: f64 = 0.5;
const GLINT_STRENGTH: f32 = 0.75;

/// A GUI icon name with this appended bakes with the glint, again every
/// frame as it scrolls.
pub const GLINT_SUFFIX: &str = "#glint";

/// Vanilla `ItemStack.hasFoil`: the override when set, else enchanted.
pub fn has_foil(stack: &ItemStackData) -> bool {
    if let Some(glint) = stack.component::<EnchantmentGlintOverride>() {
        return glint.glint;
    }
    stack
        .component::<Enchantments>()
        .is_some_and(|enchantments| !enchantments.is_empty())
}

/// `name` and whether it ends in [`GLINT_SUFFIX`].
pub fn split_glint(name: &str) -> (&str, bool) {
    match name.strip_suffix(GLINT_SUFFIX) {
        Some(base) => (base, true),
        None => (name, false),
    }
}

/// The texture scale for a mesh sampling an atlas `atlas_px` wide: vanilla's
/// `GLINT_TEXTURING` 8 over its 1024 px sheet, so a sprite shows as much
/// glint whatever this atlas's size.
pub fn atlas_scale(atlas_px: u32) -> f32 {
    8.0 * atlas_px as f32 / 1024.0
}

/// `ENTITY_GLINT_TEXTURING`'s scale, for a head mesh sampling a whole skin.
pub const SKIN_SCALE: f32 = 0.5;

/// The glint copy's marks: `TextureTransform.setupGlintTexturing`'s scroll
/// at this moment, `scale`, and the strength.
pub(super) fn marks(scale: f32) -> ItemMarks {
    static START: OnceLock<Instant> = OnceLock::new();
    let millis = START.get_or_init(Instant::now).elapsed().as_millis() as f64;
    let l = (millis * GLINT_SPEED * 8.0) as i64;
    let x = (l % 110_000) as f32 / 110_000.0;
    let y = (l % 30_000) as f32 / 30_000.0;
    ItemMarks {
        outline_color: 0,
        overlay: [x, y, scale, GLINT_STRENGTH],
    }
}

/// A pipeline drawing glint copies into one item pipeline's targets, and the
/// glint texture bound in its atlas's place.
pub(super) struct GlintPass {
    pipeline: rhi::backend::RenderPipeline,
    group: Option<rhi::backend::BindGroup>,
    /// The item atlas's width, which the meshes' UVs span.
    pub(super) atlas_px: u32,
    front_face: rhi::FrontFace,
    world_lighting: bool,
}

impl GlintPass {
    pub(super) fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        shared: &ItemPipelineShared,
        front_face: rhi::FrontFace,
        world_lighting: bool,
        atlas_px: u32,
    ) -> Self {
        Self {
            pipeline: create_pipeline(device, targets, shared, front_face, world_lighting),
            group: None,
            atlas_px,
            front_face,
            world_lighting,
        }
    }

    pub(super) fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        shared: &ItemPipelineShared,
    ) {
        self.pipeline.destroy(device);
        self.pipeline = create_pipeline(
            device,
            targets,
            shared,
            self.front_face,
            self.world_lighting,
        );
    }

    /// Binds `texture` (the glint, from the resource packs) for the draws.
    pub(super) fn set_texture(
        &mut self,
        device: &rhi::backend::Device,
        shared: &ItemPipelineShared,
        texture: Option<rhi::backend::TextureHandle>,
    ) {
        if let Some(group) = self.group.take() {
            group.destroy(device);
        }
        self.group = texture.map(|texture| shared.texture_group(device, texture));
    }

    pub(super) fn ready(&self) -> bool {
        self.group.is_some()
    }

    /// [`marks`] for a copy of the mesh `name`.
    pub(super) fn marks_for(&self, name: &str) -> ItemMarks {
        if name.starts_with(super::item_entity::HEAD_SKIN_ITEM_PREFIX) {
            marks(SKIN_SCALE)
        } else {
            marks(atlas_scale(self.atlas_px))
        }
    }

    /// Binds the pipeline and the glint for draws of copies pushed with
    /// [`marks`].
    pub(super) fn bind(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        shared: &ItemPipelineShared,
        frame: usize,
    ) {
        shared.bind(pass, frame, self.pipeline);
        shared.bind_texture(pass, self.group);
    }

    pub(super) fn destroy(&mut self, device: &rhi::backend::Device) {
        if let Some(group) = self.group.take() {
            group.destroy(device);
        }
        self.pipeline.destroy(device);
    }
}

fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    shared: &ItemPipelineShared,
    front_face: rhi::FrontFace,
    world_lighting: bool,
) -> rhi::backend::RenderPipeline {
    let vertex_shader: rhi::Shader = if world_lighting {
        shader::include_shader!("item_entity_world.vert")
    } else {
        shader::include_shader!("item_entity.vert")
    };
    rhi::backend::create_render_pipeline(
        device,
        targets,
        shared.pipeline_layout,
        &rhi::RenderPipelineDesc {
            cull_mode: rhi::CullMode::Back,
            front_face,
            // Vanilla's glint tests for its item's own depth and writes none.
            depth: Some(rhi::DepthState {
                write: false,
                compare: rhi::CompareFunction::Equal,
                bias: None,
            }),
            blend: Some(rhi::BlendState::GLINT),
            ..rhi::RenderPipelineDesc::new(
                "item glint",
                vertex_shader,
                shader::include_shader!("item_glint.frag"),
                super::item_entity::ITEM_VERTEX_BUFFERS,
            )
        },
    )
}
