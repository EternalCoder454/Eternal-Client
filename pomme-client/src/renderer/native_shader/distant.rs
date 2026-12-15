//! Eternal: distant terrain's native variant. The quads draw unlit
//! (`native_distant.frag`) into distant's own image, and this blit
//! (`native_distant_blit.frag`) lights, hazes and grades the image the way
//! the deferred and tonemap passes do the chunks, so the two meet without a
//! seam. Its pipeline is made the first time distant terrain draws while the
//! native shader does.

use crate::renderer::{rhi, shader};

pub struct NativeDistantBlit {
    layout: rhi::backend::PipelineLayout,
    pipeline: rhi::backend::RenderPipeline,
}

impl NativeDistantBlit {
    /// `frame` is the native frame set's layout, `inputs` distant's blit
    /// inputs, `sky` the tonemap's (whose uniform is the sky's parameters).
    pub fn new(
        device: &rhi::backend::Device,
        swapchain: rhi::backend::PipelineTargets,
        frame: rhi::backend::BindGroupLayout,
        inputs: rhi::backend::BindGroupLayout,
        sky: rhi::backend::BindGroupLayout,
    ) -> Self {
        let layout = rhi::backend::create_pipeline_layout(
            device,
            &[frame, inputs, sky],
            Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::FRAGMENT,
                size: 96,
            }),
        );
        let pipeline = rhi::backend::create_render_pipeline(
            device,
            swapchain,
            layout,
            &rhi::RenderPipelineDesc {
                depth: Some(rhi::DepthState::WRITE),
                blend: Some(rhi::BlendState::TRANSLUCENT),
                ..rhi::RenderPipelineDesc::new(
                    "native distant blit",
                    shader::include_shader!("blur.vert"),
                    shader::include_shader!("native/native_distant_blit.frag"),
                    &[],
                )
            },
        );
        Self { layout, pipeline }
    }

    pub fn pipeline(&self) -> &rhi::backend::RenderPipeline {
        &self.pipeline
    }

    pub fn destroy(self, device: &rhi::backend::Device) {
        self.pipeline.destroy(device);
        self.layout.destroy(device);
    }
}
