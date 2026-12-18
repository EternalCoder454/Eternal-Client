use pyronyx::khr::surface::SurfacePhysicalDevice;
use pyronyx::khr::swapchain::SwapchainDevice;
use pyronyx::vk;

use super::{Context, ContextError};
use crate as rhi;
use crate::vsync_mode::VsyncMode;

/// An 8-bit UNORM format, BGRA (desktop drivers) or RGBA (Android), so the
/// display gets the gamma-space bytes as vanilla's present blit does; else the
/// first one offered.
/// TODO: a surface offering only sRGB formats would encode the frame again.
fn choose_format(formats: &[vk::SurfaceFormatKHR]) -> vk::SurfaceFormatKHR {
    [vk::Format::B8G8R8A8Unorm, vk::Format::R8G8B8A8Unorm]
        .into_iter()
        .find_map(|want| {
            formats
                .iter()
                .copied()
                .find(|f| f.format == want && f.color_space == vk::ColorSpaceKHR::SrgbNonlinear)
        })
        .unwrap_or(formats[0])
}

/// Opaque when the surface allows it; some Android surfaces offer only Inherit.
fn choose_composite_alpha(supported: vk::CompositeAlphaFlagsKHR) -> vk::CompositeAlphaFlagsKHR {
    [
        vk::CompositeAlphaFlagsKHR::Opaque,
        vk::CompositeAlphaFlagsKHR::Inherit,
    ]
    .into_iter()
    .find(|&alpha| supported.contains(alpha))
    // Eternal: else whichever the surface does offer (one is always set);
    // asking for one it doesn't is invalid.
    .unwrap_or_else(|| {
        [
            vk::CompositeAlphaFlagsKHR::PreMultiplied,
            vk::CompositeAlphaFlagsKHR::PostMultiplied,
        ]
        .into_iter()
        .find(|&alpha| supported.contains(alpha))
        .unwrap_or(vk::CompositeAlphaFlagsKHR::Opaque)
    })
}

/// Identity, so the compositor rotates for a phone held sideways from its
/// natural orientation; `current_transform` would claim the image is already
/// rotated.
///
/// TODO: pre-rotate (render rotated and pass `current_transform`) to skip the
/// compositor's rotation pass.
fn choose_pre_transform(caps: &vk::SurfaceCapabilitiesKHR) -> vk::SurfaceTransformFlagsKHR {
    if caps
        .supported_transforms
        .contains(vk::SurfaceTransformFlagsKHR::Identity)
    {
        vk::SurfaceTransformFlagsKHR::Identity
    } else {
        caps.current_transform
    }
}

/// Eternal: the copy usages the surface allows; `ETERNAL_TEST_NO_COPY_OUT=1`
/// drops copying from it, as some drivers do, to test that path (which
/// also turns screenshots off, so not under `ETERNAL_VK_MINIMAL`).
fn copy_usage(caps: &vk::SurfaceCapabilitiesKHR) -> vk::ImageUsageFlags {
    let mut usage = caps.supported_usage_flags;
    if std::env::var_os("ETERNAL_TEST_NO_COPY_OUT").is_some_and(|v| v == "1") {
        usage &= !vk::ImageUsageFlags::TransferSrc;
    }
    usage
}

pub struct Swapchain {
    pub(super) handle: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    image_views: Vec<vk::ImageView>,
    pub format: vk::SurfaceFormatKHR,
    pub extent: rhi::Extent,
    pub present_mode: vk::PresentModeKHR,
    pub depth: super::Texture,
    /// Eternal: while a frame draws offscreen ([`Self::begin_offscreen`]),
    /// its image, and the swapchain's own depth and extent set aside.
    offscreen: Option<Offscreen>,
    /// The images take blits, for an offscreen frame to show.
    blit_target: bool,
    /// Eternal: the images can be copied from, for a screenshot.
    copy_source: bool,
    /// Eternal: Render Scale's image and depth for the 3D world, kept
    /// between frames; swapped in by [`Self::enter_scaled`].
    scaled: Option<Scaled>,
    scaled_active: bool,
}

/// Eternal: the world's image at Render Scale's size, which the frame's
/// `extent` and `depth` are swapped for while the world draws.
struct Scaled {
    color: super::Texture,
    depth: super::Texture,
    extent: rhi::Extent,
}

/// Eternal: an offscreen frame's image, and what it displaced.
struct Offscreen {
    color: super::Texture,
    depth: super::Texture,
    extent: rhi::Extent,
}

impl Swapchain {
    pub fn new(
        ctx: &Context,
        width: u32,
        height: u32,
        vsync: VsyncMode,
    ) -> Result<Self, ContextError> {
        Self::replacing(ctx, width, height, vsync, vk::SwapchainKHR::null())
    }

    /// A swapchain taking over presentation from `old_swapchain`.
    fn replacing(
        ctx: &Context,
        width: u32,
        height: u32,
        vsync: VsyncMode,
        old_swapchain: vk::SwapchainKHR,
    ) -> Result<Self, ContextError> {
        let caps = ctx.physical_device.get_surface_capabilities(ctx.surface)?;
        let formats = ctx.physical_device.get_surface_formats(ctx.surface)?;
        let present_modes = ctx.physical_device.get_surface_present_modes(ctx.surface)?;
        // Eternal: some drivers list no formats for a surface they can't
        // drive (or for a moment while it changes): an error to recreate
        // from, not an index panic.
        if formats.is_empty() {
            return Err(ContextError::Step {
                step: "Listing the window's pixel formats",
                error: vk::Error::SurfaceLostKHR,
            });
        }

        let format = choose_format(&formats);

        // Eternal: VSync Off, Mailbox or On; vanilla `GpuSurface.PresentMode`
        // for Off (Immediate, then Mailbox, then Fifo).
        let offered: Vec<rhi::PresentMode> = present_modes
            .iter()
            .filter_map(|mode| match *mode {
                vk::PresentModeKHR::Immediate => Some(rhi::PresentMode::Immediate),
                vk::PresentModeKHR::Mailbox => Some(rhi::PresentMode::Mailbox),
                vk::PresentModeKHR::Fifo => Some(rhi::PresentMode::Fifo),
                _ => None,
            })
            .collect();
        let present_mode = match vsync.choose(&offered) {
            rhi::PresentMode::Immediate => vk::PresentModeKHR::Immediate,
            rhi::PresentMode::Mailbox => vk::PresentModeKHR::Mailbox,
            _ => vk::PresentModeKHR::Fifo,
        };

        // Prefer the surface's reported drawable size: when `current_extent` is
        // defined (not u32::MAX, as on macOS/MoltenVK), the Vulkan spec
        // requires using it. Falling back to the window size here is what
        // letterboxed the image in native fullscreen.
        let extent = if caps.current_extent.width != u32::MAX {
            caps.current_extent
        } else {
            vk::Extent2D {
                width: width.clamp(caps.min_image_extent.width, caps.max_image_extent.width),
                height: height.clamp(caps.min_image_extent.height, caps.max_image_extent.height),
            }
        };
        // Guard against a degenerate (0,0) extent (e.g. a minimized window
        // reporting current_extent = 0) so the aspect ratio stays finite.
        let extent = vk::Extent2D {
            width: extent.width.max(1),
            height: extent.height.max(1),
        };

        let image_count = (caps.min_image_count + 1).min(if caps.max_image_count == 0 {
            u32::MAX
        } else {
            caps.max_image_count
        });

        let (sharing_mode, queue_families): (vk::SharingMode, Vec<u32>) =
            if ctx.graphics_family != ctx.present_family {
                (
                    vk::SharingMode::Concurrent,
                    vec![ctx.graphics_family, ctx.present_family],
                )
            } else {
                (vk::SharingMode::Exclusive, vec![])
            };

        let swapchain_info = vk::SwapchainCreateInfoKHR {
            surface: ctx.surface,
            min_image_count: image_count,
            image_format: format.format,
            image_color_space: format.color_space,
            image_extent: extent,
            image_array_layers: 1,
            // Eternal: and a blit's target where the surface allows, for an
            // offscreen frame to show (see `begin_offscreen`).
            // Eternal: copies out (screenshots) only where the surface allows
            // them; asking for an unsupported usage failed the swapchain,
            // and with it the game, on drivers that lack it.
            image_usage: vk::ImageUsageFlags::ColorAttachment
                | (copy_usage(&caps)
                    & (vk::ImageUsageFlags::TransferSrc | vk::ImageUsageFlags::TransferDst)),
            image_sharing_mode: sharing_mode,
            queue_family_index_count: queue_families.len() as u32,
            queue_family_indices: queue_families.as_ptr(),
            pre_transform: choose_pre_transform(&caps),
            composite_alpha: choose_composite_alpha(caps.supported_composite_alpha),
            present_mode,
            clipped: vk::TRUE,
            old_swapchain,
            ..Default::default()
        };

        // Eternal: Reflex needs its swapchains made for it.
        let mut latency = super::gpu_profile::swapchain_latency_info(&ctx.gpu_profile);
        let swapchain_info = match latency.as_mut() {
            Some(latency) => swapchain_info.next(latency),
            None => swapchain_info,
        };
        let swapchain = ctx.device.raw.create_swapchain(&swapchain_info, None)?;
        super::gpu_profile::on_swapchain(&ctx.gpu_profile, &ctx.device.raw, swapchain);
        let images = ctx.device.raw.get_swapchain_images(swapchain)?;

        let image_views = images
            .iter()
            .map(|&img| {
                let view_info = vk::ImageViewCreateInfo {
                    image: img,
                    view_type: vk::ImageViewType::Type2D,
                    format: format.format,
                    subresource_range: super::COLOR_SUBRESOURCE_RANGE,
                    ..Default::default()
                };
                ctx.device.raw.create_image_view(&view_info, None)
            })
            .collect::<Result<Vec<_>, _>>()?;

        let extent = rhi::Extent {
            width: extent.width,
            height: extent.height,
        };
        let depth =
            super::Texture::try_new(&ctx.device, &rhi::TextureDesc::swapchain_depth(extent))
                .map_err(ContextError::Texture)?;

        Ok(Self {
            handle: swapchain,
            images,
            image_views,
            format,
            extent,
            present_mode,
            depth,
            offscreen: None,
            blit_target: caps
                .supported_usage_flags
                .contains(vk::ImageUsageFlags::TransferDst),
            copy_source: copy_usage(&caps).contains(vk::ImageUsageFlags::TransferSrc),
            scaled: None,
            scaled_active: false,
        })
    }

    /// Replaces this swapchain with one at the new size, handing the old one
    /// over so presentation carries on, and resizes `frames` to match.
    pub fn rebuild(
        &mut self,
        ctx: &Context,
        frames: &mut super::Frames,
        width: u32,
        height: u32,
        vsync: VsyncMode,
    ) -> Result<(), ContextError> {
        self.end_offscreen(&ctx.device);
        self.drop_scaled(&ctx.device);
        let new = Swapchain::replacing(ctx, width, height, vsync, self.handle)?;
        std::mem::replace(self, new).destroy(ctx);
        frames.resize(&ctx.device, self.images.len())?;
        Ok(())
    }

    pub fn image_count(&self) -> usize {
        self.images.len()
    }

    /// The targets of pipelines that draw into the swapchain.
    pub fn targets(&self) -> super::PipelineTargets {
        super::PipelineTargets::new(self.format.format, true)
    }

    /// Eternal: draws the next frame into an image of `extent` with a depth
    /// buffer to match, as if the swapchain were that size (`extent`,
    /// `depth`, [`Self::image`] and the passes all answer for it), for a
    /// screenshot bigger than the window; [`Self::ready_to_present`] then
    /// shows it scaled into the window's image.
    pub fn begin_offscreen(
        &mut self,
        device: &super::Device,
        extent: rhi::Extent,
    ) -> Result<(), String> {
        if self.offscreen.is_some() {
            return Ok(());
        }
        let desc = |label| {
            rhi::TextureDesc::new(
                label,
                extent.width,
                extent.height,
                rhi::TextureFormat::Rgba8Unorm,
                rhi::TextureUsages::RENDER_ATTACHMENT,
            )
        };
        let color = super::Texture::try_new_as(
            device,
            &desc("offscreen_frame"),
            self.format.format,
            vk::ImageUsageFlags::ColorAttachment | vk::ImageUsageFlags::TransferSrc,
        )?;
        let depth =
            match super::Texture::try_new(device, &rhi::TextureDesc::swapchain_depth(extent)) {
                Ok(depth) => depth,
                Err(error) => {
                    color.destroy(device);
                    return Err(error);
                }
            };
        self.offscreen = Some(Offscreen {
            color,
            depth: std::mem::replace(&mut self.depth, depth),
            extent: std::mem::replace(&mut self.extent, extent),
        });
        Ok(())
    }

    /// Eternal: back to drawing into the swapchain's own images; the GPU
    /// must be done with the offscreen frame.
    pub fn end_offscreen(&mut self, device: &super::Device) {
        let Some(Offscreen {
            color,
            depth,
            extent,
        }) = self.offscreen.take()
        else {
            return;
        };
        std::mem::replace(&mut self.depth, depth).destroy(device);
        self.extent = extent;
        color.destroy(device);
    }

    /// Eternal: makes sure the world's image of `extent` exists, for
    /// [`Self::enter_scaled`]; whether it was just made (what was bound to
    /// the old one must be rebuilt). The GPU is waited out when it is
    /// replaced.
    pub fn ensure_scaled(
        &mut self,
        device: &super::Device,
        extent: rhi::Extent,
    ) -> Result<bool, String> {
        if self.scaled_active {
            return Ok(false);
        }
        if self.scaled.as_ref().is_some_and(|s| s.extent == extent) {
            return Ok(false);
        }
        self.drop_scaled(device);
        let desc = |label| {
            rhi::TextureDesc::new(
                label,
                extent.width,
                extent.height,
                rhi::TextureFormat::Rgba8Unorm,
                rhi::TextureUsages::RENDER_ATTACHMENT | rhi::TextureUsages::TEXTURE_BINDING,
            )
        };
        let color = super::Texture::try_new_as(
            device,
            &desc("world_scaled"),
            self.format.format,
            vk::ImageUsageFlags::ColorAttachment | vk::ImageUsageFlags::Sampled,
        )?;
        let depth =
            match super::Texture::try_new(device, &rhi::TextureDesc::swapchain_depth(extent)) {
                Ok(depth) => depth,
                Err(error) => {
                    color.destroy(device);
                    return Err(error);
                }
            };
        // Starts where every frame leaves it: waiting to be sampled.
        device.submit(|encoder| {
            encoder.transition_textures(&[super::TextureTransition::color(
                color.handle(),
                crate::TextureUse::Undefined,
                crate::TextureUse::ShaderRead,
            )]);
        });
        self.scaled = Some(Scaled {
            color,
            depth,
            extent,
        });
        Ok(true)
    }

    /// Eternal: frees the world's image.
    pub fn drop_scaled(&mut self, device: &super::Device) {
        self.leave_scaled();
        if let Some(scaled) = self.scaled.take() {
            device.wait_idle();
            scaled.color.destroy(device);
            scaled.depth.destroy(device);
        }
    }

    /// Eternal: until [`Self::leave_scaled`], `extent`, `depth` and
    /// [`Self::image`] answer for the world's image.
    pub fn enter_scaled(&mut self) -> bool {
        let Some(scaled) = &mut self.scaled else {
            return false;
        };
        if !self.scaled_active {
            std::mem::swap(&mut self.depth, &mut scaled.depth);
            std::mem::swap(&mut self.extent, &mut scaled.extent);
            self.scaled_active = true;
        }
        true
    }

    /// Eternal: back to the window's own size and depth.
    pub fn leave_scaled(&mut self) {
        if !self.scaled_active {
            return;
        }
        if let Some(scaled) = &mut self.scaled {
            std::mem::swap(&mut self.depth, &mut scaled.depth);
            std::mem::swap(&mut self.extent, &mut scaled.extent);
        }
        self.scaled_active = false;
    }

    /// Eternal: the world's image, for sampling.
    pub fn scaled_texture(&self) -> Option<super::TextureHandle> {
        self.scaled.as_ref().map(|s| s.color.handle())
    }

    /// Eternal: the world's image waits for the frame's first pass...
    pub fn scaled_to_attachment(&self, encoder: &super::CommandEncoder) {
        if let Some(scaled) = &self.scaled {
            encoder.transition_textures(&[super::TextureTransition::color(
                scaled.color.handle(),
                rhi::TextureUse::ShaderRead,
                rhi::TextureUse::ColorAttachment,
            )]);
        }
    }

    /// Eternal: ...and is sampled once its last pass is done.
    pub fn scaled_to_sampled(&self, encoder: &super::CommandEncoder) {
        if let Some(scaled) = &self.scaled {
            encoder.transition_textures(&[super::TextureTransition::color(
                scaled.color.handle(),
                rhi::TextureUse::ColorAttachment,
                rhi::TextureUse::ShaderRead,
            )]);
        }
    }

    /// Eternal: a frame is drawing offscreen.
    pub fn is_offscreen(&self) -> bool {
        self.offscreen.is_some()
    }

    /// Eternal: how [`Self::image`] is held once [`Self::ready_to_present`]
    /// has run: presenting, or a copy's source for an offscreen frame.
    pub fn presented_use(&self) -> rhi::TextureUse {
        if self.offscreen.is_some() {
            rhi::TextureUse::CopySrc
        } else {
            rhi::TextureUse::Present
        }
    }

    /// Image `index`, as the RHI takes it.
    /// Eternal: whether [`Self::image`] can be copied from now: the
    /// offscreen and Render Scale images always can.
    pub fn copyable(&self) -> bool {
        self.copy_source
            || (self.scaled_active && self.scaled.is_some())
            || self.offscreen.is_some()
    }

    pub fn image(&self, index: u32) -> super::TextureHandle {
        if self.scaled_active
            && let Some(scaled) = &self.scaled
        {
            return scaled.color.handle();
        }
        if let Some(offscreen) = &self.offscreen {
            return offscreen.color.handle();
        }
        super::TextureHandle::new(
            self.images[index as usize],
            self.image_views[index as usize],
        )
    }

    pub fn pass(&self, index: u32, color: rhi::LoadOp<[f32; 4]>) -> super::RenderPassDesc {
        super::RenderPassDesc::swapchain(
            self.image(index),
            self.format.format,
            color,
            self.depth.handle(),
            self.extent,
        )
    }

    /// As [`Self::pass`], but the depth buffer loads as `depth` says and is
    /// kept after the pass, for a frame drawn in several passes.
    pub fn pass_keeping_depth(
        &self,
        index: u32,
        color: rhi::LoadOp<[f32; 4]>,
        depth: rhi::LoadOp<f32>,
    ) -> super::RenderPassDesc {
        super::RenderPassDesc {
            depth: Some(super::DepthAttachment {
                texture: self.depth.handle(),
                load: depth,
                store: rhi::StoreOp::Store,
            }),
            ..self.pass(index, color)
        }
    }

    pub fn is_fifo(&self) -> bool {
        self.present_mode == vk::PresentModeKHR::Fifo
    }

    pub fn present_mode(&self) -> Option<rhi::PresentMode> {
        match self.present_mode {
            vk::PresentModeKHR::Immediate => Some(rhi::PresentMode::Immediate),
            vk::PresentModeKHR::Mailbox => Some(rhi::PresentMode::Mailbox),
            vk::PresentModeKHR::Fifo => Some(rhi::PresentMode::Fifo),
            vk::PresentModeKHR::FifoRelaxed => Some(rhi::PresentMode::FifoRelaxed),
            _ => None,
        }
    }

    /// Whether a suboptimal swapchain needs rebuilding: only once the surface's
    /// size changed. A phone held sideways is suboptimal on every frame (see
    /// `choose_pre_transform`), and a same-size rebuild each frame stalls it.
    /// Eternal: whether the surface has no area now (a minimised window on
    /// Windows): a swapchain can't be made for it (its largest allowed size
    /// is 0x0), so frames wait until it's restored.
    pub fn surface_is_empty(&self, ctx: &Context) -> bool {
        if self.is_offscreen() {
            return false;
        }
        ctx.physical_device
            .get_surface_capabilities(ctx.surface)
            .is_ok_and(|caps| {
                let extent = caps.current_extent;
                extent.width != u32::MAX && (extent.width == 0 || extent.height == 0)
            })
    }

    pub fn surface_resized(&self, ctx: &Context) -> bool {
        ctx.physical_device
            .get_surface_capabilities(ctx.surface)
            .is_ok_and(|caps| {
                let extent = caps.current_extent;
                // Undefined (the window decides) or minimised: nothing to
                // match.
                extent.width != u32::MAX
                    && extent.width > 0
                    && (extent.width, extent.height) != (self.extent.width, self.extent.height)
            })
    }

    /// Whether texels come out in BGRA order, as most desktop surfaces have
    /// them.
    pub fn is_bgra(&self) -> bool {
        matches!(
            self.format.format,
            vk::Format::B8G8R8A8Srgb | vk::Format::B8G8R8A8Unorm
        )
    }

    /// Hands image `index` from its last pass over to presenting.
    pub fn ready_to_present(&self, encoder: &super::CommandEncoder, index: u32) {
        // Eternal: an offscreen frame shows scaled into the window's image.
        if let Some(offscreen) = &self.offscreen {
            let window = super::TextureHandle::new(
                self.images[index as usize],
                self.image_views[index as usize],
            );
            let frame = offscreen.color.handle();
            encoder.transition_textures(&[super::TextureTransition::color(
                frame,
                rhi::TextureUse::ColorAttachment,
                rhi::TextureUse::CopySrc,
            )]);
            if self.blit_target {
                encoder.transition_textures(&[super::TextureTransition::color(
                    window,
                    rhi::TextureUse::Undefined,
                    rhi::TextureUse::CopyDst,
                )]);
                encoder.blit(
                    frame,
                    window,
                    &rhi::Blit {
                        src_level: 0,
                        src_size: [self.extent.width, self.extent.height],
                        dst_level: 0,
                        dst_size: [offscreen.extent.width, offscreen.extent.height],
                        layers: 1,
                    },
                );
                encoder.transition_textures(&[super::TextureTransition::color(
                    window,
                    rhi::TextureUse::CopyDst,
                    rhi::TextureUse::Present,
                )]);
            } else {
                encoder.transition_textures(&[super::TextureTransition::color(
                    window,
                    rhi::TextureUse::Undefined,
                    rhi::TextureUse::Present,
                )]);
            }
            return;
        }
        encoder.transition_textures(&[super::TextureTransition::color(
            self.image(index),
            rhi::TextureUse::ColorAttachment,
            rhi::TextureUse::Present,
        )]);
    }

    /// Destroys what depends on the surface: the image views and the
    /// swapchain. `destroy` then skips them.
    pub fn release_surface(&mut self, ctx: &Context) {
        let textures: Vec<_> = (0..self.image_views.len() as u32)
            .map(|index| self.image(index))
            .collect();
        ctx.device.forget_targets(&textures);
        for &view in &self.image_views {
            ctx.device.raw.destroy_image_view(view, None);
        }
        self.image_views.clear();

        ctx.device.raw.destroy_swapchain(self.handle, None);
        self.handle = vk::SwapchainKHR::null();
    }

    pub fn destroy(&mut self, ctx: &Context) {
        ctx.device.wait_idle();
        self.end_offscreen(&ctx.device);
        self.drop_scaled(&ctx.device);

        self.release_surface(ctx);

        std::mem::take(&mut self.depth).destroy(&ctx.device);
    }
}

#[cfg(test)]
mod tests {
    use pyronyx::vk;

    use super::{choose_composite_alpha, choose_format};

    fn format(format: vk::Format) -> vk::SurfaceFormatKHR {
        vk::SurfaceFormatKHR {
            format,
            color_space: vk::ColorSpaceKHR::SrgbNonlinear,
        }
    }

    #[test]
    fn prefers_a_unorm_format_in_either_channel_order() {
        let desktop = [
            format(vk::Format::B8G8R8A8Srgb),
            format(vk::Format::B8G8R8A8Unorm),
        ];
        assert_eq!(choose_format(&desktop).format, vk::Format::B8G8R8A8Unorm);
        let android = [
            format(vk::Format::R8G8B8A8Srgb),
            format(vk::Format::R8G8B8A8Unorm),
        ];
        assert_eq!(choose_format(&android).format, vk::Format::R8G8B8A8Unorm);
        let neither = [format(vk::Format::R5G6B5UnormPack16)];
        assert_eq!(
            choose_format(&neither).format,
            vk::Format::R5G6B5UnormPack16
        );
    }

    #[test]
    fn composite_alpha_falls_back_to_inherit() {
        let both = vk::CompositeAlphaFlagsKHR::Opaque | vk::CompositeAlphaFlagsKHR::Inherit;
        assert_eq!(
            choose_composite_alpha(both),
            vk::CompositeAlphaFlagsKHR::Opaque
        );
        assert_eq!(
            choose_composite_alpha(vk::CompositeAlphaFlagsKHR::Inherit),
            vk::CompositeAlphaFlagsKHR::Inherit
        );
    }
}
