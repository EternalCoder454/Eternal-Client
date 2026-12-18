//! Eternal: a shader pack's own images (`image.<name>` in
//! `shaders.properties`): storage textures every program can `imageLoad` /
//! `imageStore` (set [`IMAGE_SET`]) and sample through the sampler the
//! declaration names. Solas voxelizes light-emitting blocks into one in its
//! shadow pass and floods their light through others in `shadowcomp`.
//!
//! The images stay in Vulkan's `General` layout for their whole life, so a
//! pass that writes one and the next that reads it only need a memory
//! barrier between them ([`PackImages::barrier`]).

use eternal_rhi as rhi;
use eternal_rhi::backend::BindingResource;
pub use eternal_shaderpack::glsl::translate::IMAGE_SET;
use eternal_shaderpack::images::ImageDecl;
use rhi::{TextureTransition, TextureUse};

/// One declared image on the GPU.
struct Image {
    decl: ImageDecl,
    texture: rhi::backend::Texture,
    format: rhi::TextureFormat,
}

/// A pack's images and the bind group every program binds them through.
pub struct PackImages {
    images: Vec<Image>,
    pub layout: rhi::backend::BindGroupLayout,
    group: Option<rhi::backend::BindGroup>,
    /// The screen size relative images were made for.
    extent: rhi::Extent,
    /// The images were just made: their contents are undefined until
    /// [`PackImages::begin_frame`] clears them.
    fresh: bool,
    /// Eternal: the first image the GPU had no memory for (a 1x1 stands
    /// in); the pack is turned off.
    alloc_failure: Option<String>,
}

/// An image's texture format, from its `internalFormat` (`r8ui`, `rgba16f`,
/// ...); `None` for one no storage image can have.
fn format(internal: &str) -> Option<rhi::TextureFormat> {
    use rhi::TextureFormat as F;
    Some(match internal.to_ascii_lowercase().as_str() {
        "r8" => F::R8Unorm,
        "rg8" => F::Rg8Unorm,
        "rgba8" => F::Rgba8Unorm,
        "r8ui" => F::R8Uint,
        "rg8ui" => F::Rg8Uint,
        "rgba8ui" => F::Rgba8Uint,
        "r16ui" => F::R16Uint,
        "rg16ui" => F::Rg16Uint,
        "rgba16ui" => F::Rgba16Uint,
        "r32ui" => F::R32Uint,
        "rg32ui" => F::Rg32Uint,
        "rgba32ui" => F::Rgba32Uint,
        "r32i" => F::R32Sint,
        "rg32i" => F::Rg32Sint,
        "rgba32i" => F::Rgba32Sint,
        "r16f" => F::R16Float,
        "rg16f" => F::Rg16Float,
        "rgba16f" => F::Rgba16Float,
        "r32f" => F::R32Float,
        "rg32f" => F::Rg32Float,
        "rgba32f" => F::Rgba32Float,
        "rgba16" => F::Rgba16Unorm,
        "rgb10_a2" => F::Rgb10a2Unorm,
        "r11f_g11f_b10f" => F::Rg11b10Float,
        _ => return None,
    })
}

/// The size an image is made at: its own, or a fraction of `extent`.
fn size(decl: &ImageDecl, extent: rhi::Extent) -> (u32, u32, u32) {
    let (w, h) = if decl.relative {
        (
            (extent.width as f32 * decl.width).ceil() as u32,
            (extent.height as f32 * decl.height).ceil() as u32,
        )
    } else {
        (decl.width as u32, decl.height as u32)
    };
    (w.max(1), h.max(1), decl.depth.unwrap_or(1).max(1))
}

impl PackImages {
    /// Makes `decls`' images, each bound at its index; a declaration in a
    /// format no storage image has is left out of the set and the
    /// translator gives it a stand-in.
    pub fn new(device: &rhi::backend::Device, decls: &[ImageDecl], extent: rhi::Extent) -> Self {
        let entries: Vec<_> = decls
            .iter()
            .map(|_| rhi::BindGroupLayoutEntry {
                ty: rhi::BindingType::StorageImage,
                visibility: rhi::ShaderStages::VERTEX_FRAGMENT | rhi::ShaderStages::COMPUTE,
            })
            .collect();
        let layout = rhi::backend::create_bind_group_layout(device, &entries);
        let mut images = Self {
            images: Vec::new(),
            layout,
            group: None,
            extent,
            fresh: true,
            alloc_failure: None,
        };
        images.build(device, decls);
        images
    }

    /// Eternal: why an image didn't fit in video memory, once.
    pub fn take_alloc_failure(&mut self) -> Option<String> {
        self.alloc_failure.take()
    }

    fn build(&mut self, device: &rhi::backend::Device, decls: &[ImageDecl]) {
        self.images = decls
            .iter()
            .map(|decl| {
                let format = format(&decl.internal_format).unwrap_or(rhi::TextureFormat::R32Uint);
                let (width, height, depth) = size(decl, self.extent);
                let desc = rhi::TextureDesc {
                    label: "pack_image",
                    width,
                    height,
                    layers: depth,
                    mip_levels: 1,
                    format,
                    usage: rhi::TextureUsages::STORAGE_BINDING
                        | rhi::TextureUsages::TEXTURE_BINDING
                        | rhi::TextureUsages::COPY_DST,
                    dimension: if decl.depth.is_some() {
                        rhi::TextureViewDimension::D3
                    } else {
                        rhi::TextureViewDimension::D2
                    },
                };
                // Eternal: a format this GPU can't store to turns the pack
                // off as a failed allocation does, rather than making an
                // invalid image.
                let made = if device.supports_storage_format(format) {
                    rhi::backend::Texture::try_new(device, &desc)
                } else {
                    Err(format!(
                        "this GPU can't use {} images as a shader pack's {}",
                        decl.internal_format, decl.name
                    ))
                };
                let (texture, format) = match made {
                    Ok(texture) => (texture, format),
                    Err(error) => {
                        self.alloc_failure.get_or_insert(error);
                        // R32Uint storage images are required of every GPU.
                        let one = rhi::TextureDesc {
                            label: "pack_stand_in",
                            width: 1,
                            height: 1,
                            layers: 1,
                            format: rhi::TextureFormat::R32Uint,
                            ..desc
                        };
                        (rhi::backend::Texture::new(device, &one), one.format)
                    }
                };
                Image {
                    decl: decl.clone(),
                    texture,
                    format,
                }
            })
            .collect();
        let bindings: Vec<_> = self
            .images
            .iter()
            .enumerate()
            .map(|(i, image)| {
                (
                    i as u32,
                    BindingResource::StorageImage(image.texture.handle()),
                )
            })
            .collect();
        // Always a set, empty without images, so set 4 can be bound ahead of
        // the pack's buffers at set 5.
        self.group = Some(device.create_bind_group(self.layout, &bindings));
        self.fresh = true;
    }

    /// Whether the pack declares any image.
    pub fn any(&self) -> bool {
        !self.images.is_empty()
    }

    /// The bind group for [`IMAGE_SET`].
    pub fn group(&self) -> Option<rhi::backend::BindGroup> {
        self.group
    }

    /// The image the sampler `name` reads, sampled where it stays.
    pub fn sampled(&self, name: &str) -> Option<(rhi::backend::TextureHandle, bool)> {
        self.images
            .iter()
            .find(|image| image.decl.sampler == name)
            .map(|image| (image.texture.handle(), image.format.is_integer()))
    }

    /// Remakes the screen-relative images for a new screen size.
    pub fn resize(&mut self, device: &rhi::backend::Device, extent: rhi::Extent) {
        if extent == self.extent || !self.images.iter().any(|i| i.decl.relative) {
            self.extent = extent;
            return;
        }
        let decls: Vec<_> = self.images.iter().map(|i| i.decl.clone()).collect();
        self.release(device);
        self.extent = extent;
        self.build(device, &decls);
    }

    /// Moves new images into `General` and clears the ones that clear every
    /// frame (and, on their first frame, all of them); then waits for the
    /// clears before any shader touches them.
    pub fn begin_frame(&mut self, encoder: &rhi::backend::CommandEncoder) {
        if self.images.is_empty() {
            return;
        }
        let fresh = std::mem::take(&mut self.fresh);
        let cleared: Vec<_> = self
            .images
            .iter()
            .filter(|i| fresh || i.decl.clear)
            .map(|i| i.texture.handle())
            .collect();
        let from = |_| {
            if fresh {
                TextureUse::Undefined
            } else {
                TextureUse::Storage
            }
        };
        let to_clear: Vec<_> = cleared
            .iter()
            .map(|&t| TextureTransition::color(t, from(t), TextureUse::CopyDst))
            .collect();
        encoder.transition_textures(&to_clear);
        for &texture in &cleared {
            encoder.clear_texture(texture, rhi::TextureRange::BASE, [0.0; 4]);
        }
        let back: Vec<_> = cleared
            .iter()
            .map(|&t| TextureTransition::color(t, TextureUse::CopyDst, TextureUse::Storage))
            .collect();
        encoder.transition_textures(&back);
        self.barrier(encoder);
    }

    /// Makes every shader write to the images (and the pack's storage
    /// buffers) visible to every later shader read.
    pub fn barrier(&self, encoder: &rhi::backend::CommandEncoder) {
        if self.images.is_empty() {
            return;
        }
        encoder.transition_buffers(rhi::BufferUse::AnyShader, rhi::BufferUse::AnyShader);
    }

    fn release(&mut self, device: &rhi::backend::Device) {
        if let Some(group) = self.group.take() {
            eternal_terrain::util::destroy_bind_groups(device, [group]);
        }
        for image in self.images.drain(..) {
            image.texture.destroy(device);
        }
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        self.release(device);
        self.layout.destroy(device);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_formats() {
        assert_eq!(format("r8ui"), Some(rhi::TextureFormat::R8Uint));
        assert_eq!(format("RGBA16F"), Some(rhi::TextureFormat::Rgba16Float));
        assert_eq!(format("rgb8"), None);
    }

    #[test]
    fn relative_images_follow_the_screen() {
        let decl = ImageDecl {
            name: "a".into(),
            sampler: "s".into(),
            format: "RGBA".into(),
            internal_format: "rgba16f".into(),
            pixel_type: "HALF_FLOAT".into(),
            clear: false,
            relative: true,
            width: 0.5,
            height: 0.25,
            depth: None,
        };
        let extent = rhi::Extent {
            width: 1920,
            height: 1080,
        };
        assert_eq!(size(&decl, extent), (960, 270, 1));
        let voxels = ImageDecl {
            relative: false,
            width: 128.0,
            height: 64.0,
            depth: Some(128),
            ..decl
        };
        assert_eq!(size(&voxels, extent), (128, 64, 128));
    }
}

/// Eternal: a pack's storage buffers (`bufferObject.<n>` in
/// `shaders.properties`), each bound at its index in set [`BUFFER_SET`] for
/// every program's `buffer` blocks. Zeroed when made; they keep their
/// contents across frames, as Iris's do.
pub struct PackBuffers {
    buffers: Vec<rhi::backend::Buffer>,
    sizes: std::collections::BTreeMap<u32, u64>,
    pub layout: rhi::backend::BindGroupLayout,
    group: Option<rhi::backend::BindGroup>,
    /// Zeroed on the next [`PackBuffers::begin_frame`].
    fresh: bool,
    /// Eternal: the first buffer the GPU had no memory for (16 bytes stand
    /// in); the pack is turned off.
    alloc_failure: Option<String>,
}

pub use eternal_shaderpack::glsl::translate::BUFFER_SET;

impl PackBuffers {
    /// Eternal: why a buffer didn't fit in video memory, once.
    pub fn take_alloc_failure(&mut self) -> Option<String> {
        self.alloc_failure.take()
    }

    /// One buffer per index up to the highest declared, an undeclared one
    /// 16 bytes.
    pub fn new(device: &rhi::backend::Device, sizes: std::collections::BTreeMap<u32, u64>) -> Self {
        let count = sizes.keys().next_back().map_or(0, |&max| max as usize + 1);
        let entries: Vec<_> = (0..count)
            .map(|_| rhi::BindGroupLayoutEntry {
                ty: rhi::BindingType::StorageBuffer,
                visibility: rhi::ShaderStages::VERTEX_FRAGMENT | rhi::ShaderStages::COMPUTE,
            })
            .collect();
        let layout = rhi::backend::create_bind_group_layout(device, &entries);
        let mut alloc_failure = None;
        let buffers: Vec<_> = (0..count as u32)
            .map(|i| {
                let make = |label, size| {
                    rhi::backend::Buffer::try_new(
                        device,
                        label,
                        size,
                        rhi::BufferUsages::STORAGE
                            | rhi::BufferUsages::COPY_DST
                            | rhi::BufferUsages::INDIRECT,
                        rhi::MemoryLocation::Device,
                    )
                };
                // Eternal: a size the GPU can't hold (a pack may declare
                // any) turns the pack off rather than ending the game.
                let size = sizes.get(&i).copied().unwrap_or(16);
                // Eternal: bound whole, so past the driver's binding limit
                // it can't be used, however much memory there is.
                let made = if size > device.max_storage_buffer_range {
                    Err(format!(
                        "shader pack buffer {i} is {} MiB, past this driver's {} MiB limit",
                        size >> 20,
                        device.max_storage_buffer_range >> 20
                    ))
                } else {
                    make("pack_buffer_object", size)
                };
                made.unwrap_or_else(|error| {
                    alloc_failure.get_or_insert(error);
                    make("pack_stand_in", 16).expect("a 16-byte buffer")
                })
            })
            .collect();
        let bindings: Vec<_> = buffers
            .iter()
            .enumerate()
            .map(|(i, b)| (i as u32, BindingResource::storage(b, b.size())))
            .collect();
        let group = (!bindings.is_empty()).then(|| device.create_bind_group(layout, &bindings));
        Self {
            buffers,
            sizes,
            layout,
            group,
            fresh: true,
            alloc_failure,
        }
    }

    pub fn any(&self) -> bool {
        !self.buffers.is_empty()
    }

    pub fn group(&self) -> Option<rhi::backend::BindGroup> {
        self.group
    }

    /// Buffer `index`, for an indirect dispatch.
    pub fn buffer(&self, index: u32) -> Option<rhi::backend::BufferHandle> {
        self.buffers.get(index as usize).map(|b| b.handle())
    }

    /// Eternal: buffer `index`'s size in bytes.
    pub fn buffer_size(&self, index: u32) -> Option<u64> {
        self.buffers.get(index as usize).map(|b| b.size())
    }

    /// Zeroes new buffers before any shader reads them.
    pub fn begin_frame(&mut self, encoder: &rhi::backend::CommandEncoder) {
        if !std::mem::take(&mut self.fresh) || self.buffers.is_empty() {
            return;
        }
        for buffer in &self.buffers {
            encoder.fill_buffer(buffer.handle(), 0, buffer.size(), 0);
        }
        encoder.transition_buffers(rhi::BufferUse::CopyDst, rhi::BufferUse::AnyShader);
    }

    /// The declared sizes, to see whether a resize changes them.
    pub fn sizes(&self) -> &std::collections::BTreeMap<u32, u64> {
        &self.sizes
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        if let Some(group) = self.group.take() {
            eternal_terrain::util::destroy_bind_groups(device, [group]);
        }
        eternal_terrain::util::destroy_buffers(device, &mut self.buffers);
        self.layout.destroy(device);
    }
}
