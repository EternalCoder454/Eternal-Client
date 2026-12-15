//! Eternal: the native shader's render targets, all at the world image's
//! size: the G-buffer and the HDR image. Depth is the swapchain's own, which
//! the entities and text drawn afterwards test against. Retired together
//! with `util::Retired` on a resize, never waited out.

use crate::renderer::rhi::{self, TextureFormat, TextureTransition, TextureUse};

pub const ALBEDO_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
pub const NORMAL_FORMAT: TextureFormat = TextureFormat::Rgba16Float;
pub const LIGHT_FORMAT: TextureFormat = TextureFormat::Rg8Unorm;
pub const HDR_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

pub struct Targets {
    pub extent: rhi::Extent,
    pub albedo: rhi::backend::Texture,
    pub normal: rhi::backend::Texture,
    pub light: rhi::backend::Texture,
    pub hdr: rhi::backend::Texture,
}

impl Targets {
    pub fn new(device: &rhi::backend::Device, extent: rhi::Extent) -> Self {
        let make = |label, format| {
            rhi::backend::Texture::new(
                device,
                &rhi::TextureDesc::new(
                    label,
                    extent.width,
                    extent.height,
                    format,
                    rhi::TextureUsages::RENDER_ATTACHMENT | rhi::TextureUsages::TEXTURE_BINDING,
                ),
            )
        };
        let this = Self {
            extent,
            albedo: make("native_albedo", ALBEDO_FORMAT),
            normal: make("native_normal", NORMAL_FORMAT),
            light: make("native_light", LIGHT_FORMAT),
            hdr: make("native_hdr", HDR_FORMAT),
        };
        let start: Vec<_> = this
            .all()
            .map(|t| TextureTransition::color(t, TextureUse::Undefined, TextureUse::ShaderRead))
            .to_vec();
        device.submit(|encoder| encoder.transition_textures(&start));
        this
    }

    pub fn all(&self) -> [rhi::backend::TextureHandle; 4] {
        [
            self.albedo.handle(),
            self.normal.handle(),
            self.light.handle(),
            self.hdr.handle(),
        ]
    }

    pub fn destroy(self, device: &rhi::backend::Device) {
        for texture in [self.albedo, self.normal, self.light, self.hdr] {
            texture.destroy(device);
        }
    }
}
