//! Eternal: the native shader's deferred lighting pass: the G-buffer into
//! linear HDR.

use super::targets::HDR_FORMAT;
use crate::renderer::{rhi, shader};

pub fn create(
    device: &rhi::backend::Device,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    let desc = rhi::RenderPipelineDesc::new(
        "native deferred",
        shader::include_shader!("native/native_fullscreen.vert"),
        shader::include_shader!("native/native_deferred.frag"),
        &[],
    );
    let targets =
        rhi::backend::PipelineTargets::new(rhi::backend::texture_format(HDR_FORMAT), false);
    rhi::backend::create_render_pipeline(device, targets, layout, &desc)
}
