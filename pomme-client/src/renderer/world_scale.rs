//! Eternal: Render Scale. The 3D world draws into an image of its own at
//! the setting's percent of the window, which [`WorldScaler`] then lays over
//! the window's image, bilinear and optionally sharpened (AMD FidelityFX
//! CAS); the HUD, text and menus draw after, at the window's size. At 100%
//! none of this runs.

use super::pipelines::post;
use super::{rhi, shader, util};

/// The CAS strength: AMD's default, which sharpens without ringing.
const SHARPNESS: f32 = 0.6;

/// The world's image size for `percent` of `window`, at least 1 by 1.
pub fn scaled_extent(window: rhi::Extent, percent: u32) -> rhi::Extent {
    let scale = |side: u32| ((u64::from(side) * u64::from(percent) + 50) / 100).max(1) as u32;
    rhi::Extent {
        width: scale(window.width),
        height: scale(window.height),
    }
}

pub struct WorldScaler {
    layout: rhi::backend::BindGroupLayout,
    pipeline_layout: rhi::backend::PipelineLayout,
    pipeline: rhi::backend::RenderPipeline,
    sampler: rhi::backend::Sampler,
    group: Option<rhi::backend::BindGroup>,
}

impl WorldScaler {
    pub fn new(
        device: &rhi::backend::Device,
        frame_targets: rhi::backend::PipelineTargets,
    ) -> Self {
        let layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout =
            rhi::backend::create_pipeline_layout(device, &[layout], Some(post::PUSH_CONSTANTS));
        Self {
            pipeline: create_pipeline(device, frame_targets, pipeline_layout),
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR),
            layout,
            pipeline_layout,
            group: None,
        }
    }

    /// Points the scaler at the world's image.
    pub fn bind(&mut self, device: &rhi::backend::Device, world: rhi::backend::TextureHandle) {
        match &mut self.group {
            Some(group) => group.replace(
                device,
                self.layout,
                &util::texture_binding(world, self.sampler),
            ),
            None => {
                self.group = Some(util::create_texture_group(
                    device,
                    self.layout,
                    world,
                    self.sampler,
                ));
            }
        }
    }

    /// The world's image over the whole window image.
    pub fn draw(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        window: rhi::Extent,
        world: rhi::Extent,
        sharpen: bool,
    ) {
        let Some(group) = self.group else {
            return;
        };
        let uniforms = [
            1.0 / window.width.max(1) as f32,
            1.0 / window.height.max(1) as f32,
            if sharpen { SHARPNESS } else { -1.0 },
            if world.width > window.width { 1.0 } else { 0.0 },
        ];
        post::draw(pass, &self.pipeline, group, &uniforms);
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        frame_targets: rhi::backend::PipelineTargets,
    ) {
        self.pipeline.destroy(device);
        self.pipeline = create_pipeline(device, frame_targets, self.pipeline_layout);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        self.pipeline.destroy(device);
        if let Some(group) = self.group.take() {
            group.destroy(device);
        }
        self.pipeline_layout.destroy(device);
        self.layout.destroy(device);
        self.sampler.destroy(device);
    }
}

fn create_pipeline(
    device: &rhi::backend::Device,
    frame_targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    post::create_pipeline(
        device,
        frame_targets,
        layout,
        "world upscale",
        None,
        shader::include_shader!("world_upscale.frag"),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_extent_rounds_and_never_reaches_zero() {
        let window = rhi::Extent {
            width: 1920,
            height: 1080,
        };
        let half = scaled_extent(window, 50);
        assert_eq!((half.width, half.height), (960, 540));
        let big = scaled_extent(window, 150);
        assert_eq!((big.width, big.height), (2880, 1620));
        let tiny = scaled_extent(
            rhi::Extent {
                width: 1,
                height: 1,
            },
            50,
        );
        assert_eq!((tiny.width, tiny.height), (1, 1));
    }
}
