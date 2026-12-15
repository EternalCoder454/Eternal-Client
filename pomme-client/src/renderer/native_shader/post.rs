//! Eternal: the native shader's last pass: the HDR scene tonemapped over
//! the vanilla sky, drawn inside the swapchain pass.

use crate::renderer::{rhi, shader};

pub fn create(
    device: &rhi::backend::Device,
    layout: rhi::backend::PipelineLayout,
    swapchain: rhi::backend::PipelineTargets,
) -> rhi::backend::RenderPipeline {
    let desc = rhi::RenderPipelineDesc::new(
        "native tonemap",
        shader::include_shader!("native/native_fullscreen.vert"),
        shader::include_shader!("native/native_tonemap.frag"),
        &[],
    );
    rhi::backend::create_render_pipeline(device, swapchain, layout, &desc)
}
