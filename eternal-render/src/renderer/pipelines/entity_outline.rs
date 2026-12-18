//! Vanilla's glowing outline (`post_effect/entity_outline.json`): outlined
//! entities draw flat into `outline`, a sobel pass keeps their edges, two box
//! blurs soften the band, and the result blends over the frame after the
//! hand, before the HUD.

/// The target the outline geometry draws into: colour only, so outlines show
/// through the world.
pub use post::targets;

use super::post;
use crate::renderer::{rhi, shader, util};

pub struct EntityOutline {
    /// Eternal: made when glowing entities first draw, freed after
    /// [`post::TARGET_IDLE`] without them.
    targets: Option<OutlineTargets>,
    /// When [`Self::begin`] last ran.
    last_used: std::time::Instant,
    nearest: rhi::backend::Sampler,
    linear: rhi::backend::Sampler,
    texture_layout: rhi::backend::BindGroupLayout,
    pipeline_layout: rhi::backend::PipelineLayout,
    sobel: rhi::backend::RenderPipeline,
    blur: rhi::backend::RenderPipeline,
    blit: rhi::backend::RenderPipeline,
    composite: rhi::backend::RenderPipeline,
    /// The frame's size, which the targets are made at.
    extent: rhi::Extent,
}

/// `outline` and `swap`, screen-size, with their nearest and bilinear groups.
struct OutlineTargets {
    outline: rhi::backend::Texture,
    swap: rhi::backend::Texture,
    outline_nearest: rhi::backend::BindGroup,
    outline_linear: rhi::backend::BindGroup,
    swap_nearest: rhi::backend::BindGroup,
    swap_linear: rhi::backend::BindGroup,
}

impl OutlineTargets {
    fn new(
        device: &rhi::backend::Device,
        layout: rhi::backend::BindGroupLayout,
        nearest: rhi::backend::Sampler,
        linear: rhi::backend::Sampler,
        extent: rhi::Extent,
    ) -> Self {
        // Eternal: readied on the frame that makes them, in `begin`.
        let outline = post::create_unready_target(device, extent, "entity_outline");
        let swap = post::create_unready_target(device, extent, "entity_outline_swap");
        let group = |texture: &rhi::backend::Texture, sampler| {
            util::create_texture_group(device, layout, texture.handle(), sampler)
        };
        Self {
            outline_nearest: group(&outline, nearest),
            outline_linear: group(&outline, linear),
            swap_nearest: group(&swap, nearest),
            swap_linear: group(&swap, linear),
            outline,
            swap,
        }
    }

    fn destroy(self, device: &rhi::backend::Device) {
        self.outline.destroy(device);
        self.swap.destroy(device);
        for group in [
            self.outline_nearest,
            self.outline_linear,
            self.swap_nearest,
            self.swap_linear,
        ] {
            group.destroy(device);
        }
    }
}

impl EntityOutline {
    pub fn new(
        device: &rhi::backend::Device,
        frame_targets: rhi::backend::PipelineTargets,
        extent: rhi::Extent,
    ) -> Self {
        let nearest = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);
        let linear = rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR);
        let texture_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[texture_layout],
            Some(post::PUSH_CONSTANTS),
        );
        let pipeline = |label, fragment| {
            post::create_pipeline(
                device,
                targets(),
                pipeline_layout,
                label,
                None,
                fragment,
                None,
            )
        };
        Self {
            targets: None,
            last_used: std::time::Instant::now(),
            sobel: pipeline("entity sobel", shader::include_shader!("entity_sobel.frag")),
            blur: pipeline(
                "entity outline blur",
                shader::include_shader!("entity_outline_box_blur.frag"),
            ),
            blit: pipeline(
                "entity outline blit",
                shader::include_shader!("post_blit.frag"),
            ),
            composite: create_composite_pipeline(device, frame_targets, pipeline_layout),
            nearest,
            linear,
            texture_layout,
            pipeline_layout,
            extent,
        }
    }

    fn targets(&self) -> &OutlineTargets {
        self.targets.as_ref().expect("made by begin")
    }

    /// Opens the outline geometry's pass, cleared to transparent.
    /// Eternal: makes the targets first if they were freed or never made,
    /// set up on this frame's `encoder` rather than by a submit that waits
    /// for every frame in flight: the first glowing entity in a while no
    /// longer costs a frame.
    pub fn begin(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
    ) -> rhi::backend::RenderPassEncoder {
        self.last_used = std::time::Instant::now();
        if self.targets.is_none() {
            let made = OutlineTargets::new(
                device,
                self.texture_layout,
                self.nearest,
                self.linear,
                self.extent,
            );
            post::ready_targets(encoder, [made.outline.handle(), made.swap.handle()]);
            self.targets = Some(made);
        }
        post::open_pass(
            device,
            encoder,
            self.targets().outline.handle(),
            self.extent,
        )
    }

    /// Closes the geometry pass and runs vanilla's chain: sobel into `swap`,
    /// a horizontal then a vertical box blur, and a blit back to `outline`.
    pub fn finish(
        &self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        geometry: rhi::backend::RenderPassEncoder,
    ) {
        let targets = self.targets();
        let (outline, swap) = (targets.outline.handle(), targets.swap.handle());
        post::close_pass(encoder, geometry, outline);
        let pass = |target, pipeline, inputs, uniforms: &[f32]| {
            post::run(
                device,
                encoder,
                target,
                self.extent,
                pipeline,
                inputs,
                uniforms,
            );
        };
        pass(swap, &self.sobel, targets.outline_nearest, &[]);
        pass(outline, &self.blur, targets.swap_linear, &[1.0, 0.0]);
        // Vanilla's `(0, 1)` steps up its bottom-up GL rows; these run top
        // down. The blur's taps aren't symmetric, so the sign matters.
        pass(swap, &self.blur, targets.outline_linear, &[0.0, -1.0]);
        pass(outline, &self.blit, targets.swap_nearest, &[1.0; 4]);
    }

    /// Vanilla `blitEntityOutline`: the outlines over the frame.
    pub fn composite(&self, pass: &mut rhi::backend::RenderPassEncoder) {
        post::draw(pass, &self.composite, self.targets().outline_nearest, &[]);
    }

    /// Eternal: frees the targets once no glowing entity drew for
    /// [`post::TARGET_IDLE`], after the frames in flight that may read them.
    /// Call as a frame begins, before it records.
    pub fn trim_idle(&mut self, retired: &mut util::Retired) {
        if self.last_used.elapsed() < post::TARGET_IDLE {
            return;
        }
        if let Some(targets) = self.targets.take() {
            retired.defer(move |device| targets.destroy(device));
        }
    }

    /// A new frame size. Eternal: targets that exist are dropped, to be made
    /// at the new size on their next use; missing ones need nothing.
    pub fn resize(&mut self, device: &rhi::backend::Device, extent: rhi::Extent) {
        if extent == self.extent {
            return;
        }
        self.extent = extent;
        if let Some(targets) = self.targets.take() {
            device.wait_idle();
            targets.destroy(device);
        }
    }

    /// Rebuilds the composite against a new frame format.
    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        frame_targets: rhi::backend::PipelineTargets,
    ) {
        self.composite.destroy(device);
        self.composite = create_composite_pipeline(device, frame_targets, self.pipeline_layout);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        if let Some(targets) = self.targets.take() {
            targets.destroy(device);
        }
        for pipeline in [self.sobel, self.blur, self.blit, self.composite] {
            pipeline.destroy(device);
        }
        self.pipeline_layout.destroy(device);
        self.texture_layout.destroy(device);
        self.nearest.destroy(device);
        self.linear.destroy(device);
    }
}

/// Vanilla `ENTITY_OUTLINE_BLIT`: alpha-blended colour over the frame, its
/// alpha kept (`BlendFunction.ENTITY_OUTLINE_BLIT`), with no depth test.
fn create_composite_pipeline(
    device: &rhi::backend::Device,
    frame_targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    post::create_pipeline(
        device,
        frame_targets,
        layout,
        "entity outline composite",
        None,
        shader::include_shader!("entity_outline_composite.frag"),
        Some(rhi::BlendState {
            color: rhi::BlendComponent {
                src: rhi::BlendFactor::SrcAlpha,
                dst: rhi::BlendFactor::OneMinusSrcAlpha,
            },
            alpha: rhi::BlendComponent {
                src: rhi::BlendFactor::Zero,
                dst: rhi::BlendFactor::One,
            },
        }),
    )
}
