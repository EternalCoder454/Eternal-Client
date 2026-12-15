//! Eternal: the native shader's geometry pipelines: terrain into the
//! G-buffer (solid, cutout), and translucent terrain drawn forward over the
//! tonemapped scene.

use super::targets::{ALBEDO_FORMAT, LIGHT_FORMAT, NORMAL_FORMAT};
use crate::renderer::chunk::buffer::PACK_CHUNK_VERTEX_BUFFERS;
use crate::renderer::{rhi, shader};

pub struct GbufferPipelines {
    pub solid: rhi::backend::RenderPipeline,
    pub cutout: rhi::backend::RenderPipeline,
    pub translucent: rhi::backend::RenderPipeline,
}

pub fn gbuffer_targets() -> rhi::backend::PipelineTargets {
    let format = |f| Some(rhi::backend::texture_format(f));
    let mut targets =
        rhi::backend::PipelineTargets::new(rhi::backend::texture_format(ALBEDO_FORMAT), true);
    targets.extra_colors[0] = format(NORMAL_FORMAT);
    targets.extra_colors[1] = format(LIGHT_FORMAT);
    targets
}

pub fn create(
    device: &rhi::backend::Device,
    layout: rhi::backend::PipelineLayout,
    translucent_layout: rhi::backend::PipelineLayout,
    swapchain: rhi::backend::PipelineTargets,
) -> GbufferPipelines {
    let terrain = |label, frag| rhi::RenderPipelineDesc {
        cull_mode: rhi::CullMode::Back,
        depth: Some(rhi::DepthState::WRITE),
        ..rhi::RenderPipelineDesc::new(
            label,
            shader::include_shader!("native/native_gbuf_terrain.vert"),
            frag,
            &PACK_CHUNK_VERTEX_BUFFERS,
        )
    };
    let make = |desc: rhi::RenderPipelineDesc, targets, layout| {
        rhi::backend::create_render_pipeline(device, targets, layout, &desc)
    };
    let translucent = rhi::RenderPipelineDesc {
        depth: Some(rhi::DepthState::READ_ONLY),
        blend: Some(rhi::BlendState::TRANSLUCENT),
        ..terrain(
            "native translucent",
            shader::include_shader!("native/native_water.frag"),
        )
    };
    GbufferPipelines {
        solid: make(
            terrain(
                "native solid",
                shader::include_shader!("native/native_gbuf_terrain_solid.frag"),
            ),
            gbuffer_targets(),
            layout,
        ),
        cutout: make(
            terrain(
                "native cutout",
                shader::include_shader!("native/native_gbuf_terrain.frag"),
            ),
            gbuffer_targets(),
            layout,
        ),
        translucent: make(translucent, swapchain, translucent_layout),
    }
}

impl GbufferPipelines {
    pub fn destroy(&self, device: &rhi::backend::Device) {
        self.solid.destroy(device);
        self.cutout.destroy(device);
        self.translucent.destroy(device);
    }
}
