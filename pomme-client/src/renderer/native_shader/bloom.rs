//! Eternal: the native shader's bloom and light shafts, drawn between the
//! deferred pass and the swapchain pass.
//!
//! - Bloom downsamples the lit HDR image into a five-level chain (the first
//!   level half size), then climbs back with a tent filter. Every level blends
//!   into the one above it, so the chain's weights sum to one, and the tonemap
//!   blends the scene towards the result by a small strength (kept in the
//!   image's alpha): no threshold, no light added.
//! - The shafts are a radial blur of the sky mask towards the sun or moon at
//!   quarter size (`native_shafts.frag`).
//!
//! Both images are read by the tonemap pass (`native_shafts.glsl`). With an
//! effect off, its image is cleared so the tonemap's read adds nothing.
//! Clean-room: our own design. GPL-3.0-or-later.

use rhi::{TextureTransition, TextureUse};

use super::settings::Style;
use super::targets::HDR_FORMAT;
use crate::renderer::{rhi, shader, util};

/// Downsample levels in the bloom chain.
const LEVELS: usize = 5;
/// How much of the coarser level each upsample takes.
const CLIMB: f32 = 0.62;
/// The cap on one tap of the first downsample, in HDR units.
const TAP_CAP: f32 = 24.0;

/// How strongly the scene is blended towards its blur.
pub fn bloom_strength(style: Style) -> f32 {
    match style {
        Style::Classic => 0.22,
        Style::Vivid => 0.30,
    }
}

/// How strong the glow around the sun or moon is.
pub fn glow_strength(style: Style) -> f32 {
    match style {
        Style::Classic => 0.55,
        Style::Vivid => 0.65,
    }
}

/// How strong the light shafts are.
pub fn shaft_strength(style: Style) -> f32 {
    match style {
        Style::Classic => 0.30,
        Style::Vivid => 0.45, // Eternal: 0.85 washed the scene out (user report)
    }
}

/// What a frame's passes draw.
#[derive(Clone, Copy, Debug)]
pub struct BloomFrame {
    pub bloom: bool,
    pub shafts: bool,
    /// The sun's glow: part of the bloom, in the shafts image.
    pub glow: bool,
    pub style: Style,
}

/// The pipelines and layouts, made with the renderer.
pub struct BloomPipelines {
    layout: rhi::backend::BindGroupLayout,
    shaft_layout: rhi::backend::BindGroupLayout,
    pipeline_layout: rhi::backend::PipelineLayout,
    shaft_pipeline_layout: rhi::backend::PipelineLayout,
    down: rhi::backend::RenderPipeline,
    up: rhi::backend::RenderPipeline,
    shafts: rhi::backend::RenderPipeline,
}

impl BloomPipelines {
    pub fn new(device: &rhi::backend::Device, frame_layout: rhi::backend::BindGroupLayout) -> Self {
        use rhi::{BindGroupLayoutEntry as E, ShaderStages as S};
        let layout = rhi::backend::create_bind_group_layout(
            device,
            &[
                E::texture(S::FRAGMENT),
                E::sampler(S::FRAGMENT),
                E::texture(S::FRAGMENT),
            ],
        );
        let shaft_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pc = Some(rhi::PushConstants {
            visibility: S::FRAGMENT,
            size: 16,
        });
        let pipeline_layout = rhi::backend::create_pipeline_layout(device, &[layout], pc);
        let shaft_pipeline_layout =
            rhi::backend::create_pipeline_layout(device, &[frame_layout, shaft_layout], pc);
        let targets =
            rhi::backend::PipelineTargets::new(rhi::backend::texture_format(HDR_FORMAT), false);
        let make = |name, frag, layout| {
            let desc = rhi::RenderPipelineDesc::new(
                name,
                shader::include_shader!("native/native_fullscreen.vert"),
                frag,
                &[],
            );
            rhi::backend::create_render_pipeline(device, targets, layout, &desc)
        };
        Self {
            down: make(
                "native bloom down",
                shader::include_shader!("native/native_bloom_down.frag"),
                pipeline_layout,
            ),
            up: make(
                "native bloom up",
                shader::include_shader!("native/native_bloom_up.frag"),
                pipeline_layout,
            ),
            shafts: make(
                "native shafts",
                shader::include_shader!("native/native_shafts.frag"),
                shaft_pipeline_layout,
            ),
            layout,
            shaft_layout,
            pipeline_layout,
            shaft_pipeline_layout,
        }
    }

    pub fn destroy(self, device: &rhi::backend::Device) {
        self.down.destroy(device);
        self.up.destroy(device);
        self.shafts.destroy(device);
        self.pipeline_layout.destroy(device);
        self.shaft_pipeline_layout.destroy(device);
        self.layout.destroy(device);
        self.shaft_layout.destroy(device);
    }
}

fn level_extent(extent: rhi::Extent, shift: u32) -> rhi::Extent {
    rhi::Extent {
        width: (extent.width >> shift).max(1),
        height: (extent.height >> shift).max(1),
    }
}

/// The images, sized from the world image's; retired with it on a resize.
pub struct BloomTargets {
    extent: rhi::Extent,
    down: Vec<rhi::backend::Texture>,
    /// `up[i]` is level `i` after climbing; the coarsest level climbs from
    /// `down` directly, so there are `LEVELS - 1`.
    up: Vec<rhi::backend::Texture>,
    shafts: rhi::backend::Texture,
    down_groups: Vec<rhi::backend::BindGroup>,
    up_groups: Vec<rhi::backend::BindGroup>,
    shaft_group: rhi::backend::BindGroup,
}

impl BloomTargets {
    pub fn new(
        device: &rhi::backend::Device,
        pipelines: &BloomPipelines,
        extent: rhi::Extent,
        hdr: rhi::backend::TextureHandle,
        linear: rhi::backend::Sampler,
        nearest: rhi::backend::Sampler,
    ) -> Self {
        let make = |label: &str, e: rhi::Extent| {
            rhi::backend::Texture::new(
                device,
                &rhi::TextureDesc::new(
                    label,
                    e.width,
                    e.height,
                    HDR_FORMAT,
                    rhi::TextureUsages::RENDER_ATTACHMENT | rhi::TextureUsages::TEXTURE_BINDING,
                ),
            )
        };
        let down: Vec<_> = (0..LEVELS)
            .map(|i| make("native_bloom_down", level_extent(extent, i as u32 + 1)))
            .collect();
        let up: Vec<_> = (0..LEVELS - 1)
            .map(|i| make("native_bloom_up", level_extent(extent, i as u32 + 1)))
            .collect();
        let shafts = make("native_shafts", level_extent(extent, 2));
        let group = |a: rhi::backend::TextureHandle, b: rhi::backend::TextureHandle| {
            device.create_bind_group(
                pipelines.layout,
                &[
                    (0, rhi::backend::BindingResource::Texture(a)),
                    (1, rhi::backend::BindingResource::Sampler(linear)),
                    (2, rhi::backend::BindingResource::Texture(b)),
                ],
            )
        };
        let down_groups = (0..LEVELS)
            .map(|i| {
                let src = if i == 0 { hdr } else { down[i - 1].handle() };
                group(src, src)
            })
            .collect();
        let up_groups = (0..LEVELS - 1)
            .map(|i| {
                let coarse = if i + 1 == LEVELS - 1 {
                    down[LEVELS - 1].handle()
                } else {
                    up[i + 1].handle()
                };
                group(coarse, down[i].handle())
            })
            .collect();
        let shaft_group =
            device.create_bind_group(pipelines.shaft_layout, &util::texture_binding(hdr, nearest));
        let this = Self {
            extent,
            down,
            up,
            shafts,
            down_groups,
            up_groups,
            shaft_group,
        };
        let start: Vec<_> = this
            .all()
            .into_iter()
            .map(|t| TextureTransition::color(t, TextureUse::Undefined, TextureUse::ShaderRead))
            .collect();
        device.submit(|encoder| encoder.transition_textures(&start));
        this
    }

    fn all(&self) -> Vec<rhi::backend::TextureHandle> {
        self.down
            .iter()
            .chain(&self.up)
            .chain([&self.shafts])
            .map(|t| t.handle())
            .collect()
    }

    /// The images the tonemap reads: the climbed bloom and the shafts.
    pub fn outputs(&self) -> [rhi::backend::TextureHandle; 2] {
        [self.up[0].handle(), self.shafts.handle()]
    }

    pub fn destroy(self, device: &rhi::backend::Device) {
        for t in self.down.into_iter().chain(self.up).chain([self.shafts]) {
            t.destroy(device);
        }
        util::destroy_bind_groups(device, self.down_groups);
        util::destroy_bind_groups(device, self.up_groups);
        self.shaft_group.destroy(device);
    }

    /// Records the passes. `hdr` is readable; it is left that way.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        pipelines: &BloomPipelines,
        frame_group: rhi::backend::BindGroup,
        frame: BloomFrame,
        stamp: &mut dyn FnMut(&'static str),
    ) {
        let attach = |texture| rhi::backend::ColorAttachment {
            texture,
            format: rhi::backend::texture_format(HDR_FORMAT),
            load: rhi::LoadOp::Clear([0.0; 4]),
            store: rhi::StoreOp::Store,
        };
        let to_attachment = |textures: &[rhi::backend::TextureHandle]| {
            let t: Vec<_> = textures
                .iter()
                .map(|&t| {
                    TextureTransition::color(t, TextureUse::ShaderRead, TextureUse::ColorAttachment)
                })
                .collect();
            encoder.transition_textures(&t);
        };
        let to_read = |texture| {
            encoder.transition_textures(&[TextureTransition::color(
                texture,
                TextureUse::ColorAttachment,
                TextureUse::ShaderRead,
            )]);
        };
        // One full-screen pass into `target`, or only its clear.
        let run = |target: rhi::backend::TextureHandle,
                   size: rhi::Extent,
                   pipeline: Option<&rhi::backend::RenderPipeline>,
                   groups: &[rhi::backend::BindGroup],
                   constants: [f32; 4]| {
            let mut pass = encoder.begin_render_pass(
                device,
                &rhi::backend::RenderPassDesc {
                    color: Some(attach(target)),
                    extra_colors: Vec::new(),
                    depth: None,
                    extent: size,
                },
            );
            if let Some(pipeline) = pipeline {
                pass.set_pipeline(pipeline);
                pass.set_bind_groups(0, groups);
                pass.set_push_constants(
                    rhi::ShaderStages::FRAGMENT,
                    0,
                    bytemuck::cast_slice(&constants),
                );
                pass.draw(3, 1, 0, 0);
            }
            pass.end();
            to_read(target);
        };

        if frame.bloom {
            let mut written: Vec<_> = self.down.iter().map(|t| t.handle()).collect();
            written.extend(self.up.iter().map(|t| t.handle()));
            to_attachment(&written);
            for i in 0..LEVELS {
                let src = if i == 0 {
                    self.extent
                } else {
                    level_extent(self.extent, i as u32)
                };
                let cap = if i == 0 { TAP_CAP } else { 1.0e4 };
                run(
                    self.down[i].handle(),
                    level_extent(self.extent, i as u32 + 1),
                    Some(&pipelines.down),
                    &[self.down_groups[i]],
                    [1.0 / src.width as f32, 1.0 / src.height as f32, cap, 0.0],
                );
            }
            for i in (0..LEVELS - 1).rev() {
                let coarse = level_extent(self.extent, i as u32 + 2);
                let alpha = if i == 0 {
                    bloom_strength(frame.style)
                } else {
                    1.0
                };
                run(
                    self.up[i].handle(),
                    level_extent(self.extent, i as u32 + 1),
                    Some(&pipelines.up),
                    &[self.up_groups[i]],
                    [
                        1.0 / coarse.width as f32,
                        1.0 / coarse.height as f32,
                        CLIMB,
                        alpha,
                    ],
                );
            }
        } else {
            // Alpha 0: the tonemap blends nothing in.
            let up0 = self.up[0].handle();
            to_attachment(&[up0]);
            run(up0, level_extent(self.extent, 1), None, &[], [0.0; 4]);
        }
        stamp("native bloom");

        let shafts = self.shafts.handle();
        to_attachment(&[shafts]);
        run(
            shafts,
            level_extent(self.extent, 2),
            (frame.shafts || frame.glow).then_some(&pipelines.shafts),
            &[frame_group, self.shaft_group],
            [
                if frame.shafts {
                    shaft_strength(frame.style)
                } else {
                    0.0
                },
                if frame.glow {
                    glow_strength(frame.style)
                } else {
                    0.0
                },
                0.0,
                0.0,
            ],
        );
        stamp("native shafts");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vivid_glows_more_than_classic_and_both_stay_subtle() {
        assert!(bloom_strength(Style::Vivid) > bloom_strength(Style::Classic));
        assert!(shaft_strength(Style::Vivid) > shaft_strength(Style::Classic));
        assert!(bloom_strength(Style::Vivid) < 0.5);
    }

    #[test]
    fn small_images_keep_a_pixel() {
        let e = level_extent(
            rhi::Extent {
                width: 3,
                height: 1,
            },
            5,
        );
        assert_eq!((e.width, e.height), (1, 1));
    }
}
