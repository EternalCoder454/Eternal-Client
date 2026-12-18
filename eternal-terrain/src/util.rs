use eternal_resources::{ResourceId, ResourceManager};
use eternal_rhi as rhi;

use super::MAX_FRAMES_IN_FLIGHT;

/// A texture holding `pixels`, ready for shaders to read.
pub fn create_sampled_texture(
    device: &rhi::backend::Device,
    label: &str,
    pixels: &[u8],
    width: u32,
    height: u32,
) -> rhi::backend::Texture {
    let texture = rhi::backend::Texture::new(device, &sampled_texture_desc(label, width, height));
    upload_image(
        device,
        texture.handle(),
        pixels,
        width,
        height,
        &format!("{label}_staging"),
    );
    texture
}

/// The texture at `key`, or a 16x16 white one if it won't load.
pub fn load_asset_texture(
    device: &rhi::backend::Device,
    resources: &dyn ResourceManager,
    key: &ResourceId,
) -> rhi::backend::Texture {
    let (pixels, w, h) = load_asset_png(resources, key).unwrap_or_else(|| {
        tracing::warn!("Failed to load {key}, using fallback");
        (vec![255u8; 16 * 16 * 4], 16, 16)
    });
    let texture = create_sampled_texture(device, &key.to_string(), &pixels, w, h);
    // Eternal: a pack's custom animation of this texture.
    super::custom_anim::attach(device, key, &texture, w, h);
    tracing::info!("Loaded {key} ({w}x{h})");
    texture
}

/// A texture filled by copies and read by shaders: plain RGBA8 like
/// vanilla's, which samples the gamma-space texels as they are.
pub fn sampled_texture_desc(label: &str, width: u32, height: u32) -> rhi::TextureDesc<'_> {
    rhi::TextureDesc::new(
        label,
        width,
        height,
        rhi::TextureFormat::Rgba8Unorm,
        rhi::TextureUsages::COPY_DST | rhi::TextureUsages::TEXTURE_BINDING,
    )
}

/// A compute pipeline with one bind group, its layouts, and a set per frame
/// in flight (or one, when nothing it binds is per frame).
pub struct ComputePass {
    pub pipeline: rhi::backend::ComputePipeline,
    layout: rhi::backend::PipelineLayout,
    group_layout: rhi::backend::BindGroupLayout,
    sets: Vec<rhi::backend::BindGroup>,
}

impl ComputePass {
    /// `bindings(frame)` gives the set for each of `frames`.
    pub fn new(
        device: &rhi::backend::Device,
        label: &str,
        shader: &[u8],
        entries: &[rhi::BindGroupLayoutEntry],
        push: Option<rhi::PushConstants>,
        frames: usize,
        bindings: impl Fn(usize) -> Vec<(u32, rhi::backend::BindingResource)>,
    ) -> Self {
        let group_layout = rhi::backend::create_bind_group_layout(device, entries);
        let layout = rhi::backend::create_pipeline_layout(device, &[group_layout], push);
        Self {
            pipeline: rhi::backend::create_compute_pipeline(device, layout, label, shader),
            layout,
            group_layout,
            sets: (0..frames)
                .map(|frame| device.create_bind_group(group_layout, &bindings(frame)))
                .collect(),
        }
    }

    pub fn set(&self, frame: usize) -> rhi::backend::BindGroup {
        self.sets[frame.min(self.sets.len() - 1)]
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        destroy_bind_groups(device, self.sets.drain(..));
        self.pipeline.destroy(device);
        self.layout.destroy(device);
        self.group_layout.destroy(device);
    }
}

/// One host-visible buffer per frame in flight.
pub fn create_per_frame_host_buffers(
    device: &rhi::backend::Device,
    size: u64,
    usage: rhi::BufferUsages,
    name: &str,
) -> Vec<rhi::backend::Buffer> {
    (0..MAX_FRAMES_IN_FLIGHT)
        .map(|_| rhi::backend::Buffer::new(device, name, size, usage, rhi::MemoryLocation::Host))
        .collect()
}

/// Eternal: one staging buffer per frame in flight, copy sources only, in
/// [`rhi::MemoryLocation::staging`] (out of VRAM).
pub fn create_per_frame_staging_buffers(
    device: &rhi::backend::Device,
    size: u64,
    name: &str,
) -> Vec<rhi::backend::Buffer> {
    (0..MAX_FRAMES_IN_FLIGHT)
        .map(|_| {
            rhi::backend::Buffer::new(
                device,
                name,
                size,
                rhi::BufferUsages::COPY_SRC,
                rhi::MemoryLocation::staging(),
            )
        })
        .collect()
}

/// A uniform buffer for the vertex stage, the layout [`create_uniform_sets`]
/// binds.
pub const VERTEX_UNIFORM: &[rhi::BindGroupLayoutEntry] = &[rhi::BindGroupLayoutEntry::uniform(
    rhi::ShaderStages::VERTEX,
)];
/// A uniform buffer for the vertex and fragment stages.
pub const VERTEX_FRAGMENT_UNIFORM: &[rhi::BindGroupLayoutEntry] =
    &[rhi::BindGroupLayoutEntry::uniform(
        rhi::ShaderStages::VERTEX_FRAGMENT,
    )];
/// A texture for the fragment stage, then its sampler.
pub const FRAGMENT_TEXTURE: &[rhi::BindGroupLayoutEntry] = &[
    rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::FRAGMENT),
    rhi::BindGroupLayoutEntry::sampler(rhi::ShaderStages::FRAGMENT),
];

/// The bindings of a [`FRAGMENT_TEXTURE`] group: `texture`, sampled with
/// `sampler`.
pub fn texture_binding(
    texture: rhi::backend::TextureHandle,
    sampler: rhi::backend::Sampler,
) -> [(u32, rhi::backend::BindingResource); 2] {
    [
        (0, rhi::backend::BindingResource::Texture(texture)),
        (1, rhi::backend::BindingResource::Sampler(sampler)),
    ]
}

/// A storage buffer at `binding`.
pub fn storage_binding(
    binding: u32,
    buffer: &rhi::backend::Buffer,
    bytes: u64,
) -> (u32, rhi::backend::BindingResource) {
    (
        binding,
        rhi::backend::BindingResource::storage(buffer, bytes),
    )
}

/// A uniform buffer at `binding`.
pub fn uniform_binding(
    binding: u32,
    buffer: &rhi::backend::Buffer,
    bytes: u64,
) -> (u32, rhi::backend::BindingResource) {
    (
        binding,
        rhi::backend::BindingResource::uniform(buffer, bytes),
    )
}

/// A [`FRAGMENT_TEXTURE`] group pointed at `texture`.
pub fn create_texture_group(
    device: &rhi::backend::Device,
    layout: rhi::backend::BindGroupLayout,
    texture: rhi::backend::TextureHandle,
    sampler: rhi::backend::Sampler,
) -> rhi::backend::BindGroup {
    device.create_bind_group(layout, &texture_binding(texture, sampler))
}

/// One `size`-byte uniform buffer per frame in flight, each bound to its own
/// bind group at binding 0, so a frame never rewrites one the GPU may still
/// be reading.
pub fn create_uniform_sets(
    device: &rhi::backend::Device,
    layout: rhi::backend::BindGroupLayout,
    size: u64,
    name: &str,
) -> (Vec<rhi::backend::BindGroup>, Vec<rhi::backend::Buffer>) {
    let buffers = create_per_frame_host_buffers(device, size, rhi::BufferUsages::UNIFORM, name);
    let groups = buffers
        .iter()
        .map(|buffer| device.create_bind_group(layout, &[uniform_binding(0, buffer, size)]))
        .collect();
    (groups, buffers)
}

/// Destroys buffers made by [`create_per_frame_host_buffers`] or
/// [`create_uniform_sets`] and frees their memory.
pub fn destroy_buffers(device: &rhi::backend::Device, buffers: &mut Vec<rhi::backend::Buffer>) {
    for buffer in buffers.drain(..) {
        buffer.destroy(device);
    }
}

/// Frees bind groups made by [`create_uniform_sets`] or
/// [`create_texture_group`].
pub fn destroy_bind_groups(
    device: &rhi::backend::Device,
    groups: impl IntoIterator<Item = rhi::backend::BindGroup>,
) {
    for group in groups {
        group.destroy(device);
    }
}

/// Uploads RGBA8 `pixels` into `image` through a staging buffer, freed once
/// the copy has finished.
pub fn upload_image(
    device: &rhi::backend::Device,
    image: rhi::backend::TextureHandle,
    pixels: &[u8],
    width: u32,
    height: u32,
    label: &str,
) {
    try_upload_image_level(device, image, 0, pixels, width, height, label)
        .unwrap_or_else(|error| panic!("{error}"));
}

/// Uploads RGBA8 `pixels`, `width` x `height`, into mip `level` of `image`
/// through a staging buffer of its own, freed once the copy has finished.
pub fn try_upload_image_level(
    device: &rhi::backend::Device,
    image: rhi::backend::TextureHandle,
    level: u32,
    pixels: &[u8],
    width: u32,
    height: u32,
    label: &str,
) -> Result<(), String> {
    debug_assert_eq!(pixels.len(), rgba_len(width, height));
    let row_bytes = rgba_len(width, 1);
    let band_rows = (UPLOAD_BAND_BYTES / row_bytes).max(1) as u32;
    if height > band_rows {
        return upload_image_level_in_bands(
            device, image, level, pixels, width, height, band_rows, label,
        );
    }
    let staging =
        rhi::backend::Buffer::try_with_data(device, label, pixels, rhi::BufferUsages::COPY_SRC)?;
    let uploaded = device.try_submit(|encoder| {
        encoder.upload_texture(
            staging.handle(),
            image,
            rhi::TextureRange {
                first_mip: level,
                ..rhi::TextureRange::BASE
            },
            &[rhi::TexelCopy {
                buffer_offset: 0,
                mip_level: level,
                layer: 0,
                origin: [0, 0],
                width,
                height,
            }],
        );
    });
    staging.destroy(device);
    uploaded
}

/// Eternal: the most an image level stages at once. A server pack's
/// 16384x16384 block atlas staged its 1 GB base level whole, doubling the
/// game's memory for the moment of the upload.
const UPLOAD_BAND_BYTES: usize = 64 << 20;

/// Eternal: [`try_upload_image_level`] `band_rows` rows at a time through one
/// staging buffer, each band waited on before the next is written.
#[allow(clippy::too_many_arguments)]
fn upload_image_level_in_bands(
    device: &rhi::backend::Device,
    image: rhi::backend::TextureHandle,
    level: u32,
    pixels: &[u8],
    width: u32,
    height: u32,
    band_rows: u32,
    label: &str,
) -> Result<(), String> {
    let row_bytes = rgba_len(width, 1);
    let mut staging = rhi::backend::Buffer::try_dedicated(
        device,
        label,
        (band_rows as usize * row_bytes) as u64,
        rhi::BufferUsages::COPY_SRC,
        rhi::MemoryLocation::staging(),
    )?;
    let range = rhi::TextureRange {
        first_mip: level,
        ..rhi::TextureRange::BASE
    };
    let mut result = Ok(());
    let mut y = 0;
    while y < height && result.is_ok() {
        let rows = band_rows.min(height - y);
        staging.write(&pixels[y as usize * row_bytes..][..rows as usize * row_bytes]);
        // Only the first band may discard the level's contents.
        let from = if y == 0 {
            rhi::TextureUse::Undefined
        } else {
            rhi::TextureUse::ShaderRead
        };
        let transition = |from, to| rhi::backend::TextureTransition {
            texture: image,
            range,
            from,
            to,
        };
        result = device.try_submit(|encoder| {
            encoder.transition_textures(&[transition(from, rhi::TextureUse::CopyDst)]);
            encoder.copy_buffer_to_texture(
                staging.handle(),
                image,
                &[rhi::TexelCopy {
                    buffer_offset: 0,
                    mip_level: level,
                    layer: 0,
                    origin: [0, y],
                    width,
                    height: rows,
                }],
            );
            encoder.transition_textures(&[transition(
                rhi::TextureUse::CopyDst,
                rhi::TextureUse::ShaderRead,
            )]);
        });
        y += rows;
    }
    staging.destroy(device);
    result
}

/// Eternal: how many level-0 rows of a `width` x `height` image with
/// `mip_levels` levels [`LevelBands`] stages at once: a whole number of the
/// smallest level's rows, so every level's part of a band starts on a row of
/// its own, and all levels' parts together within [`UPLOAD_BAND_BYTES`] when
/// a row allows it. No more than the image has, so a small one stages no
/// more than itself.
pub fn level_band_rows(width: u32, height: u32, mip_levels: u32) -> u32 {
    let align = 1u32 << mip_levels.saturating_sub(1);
    // Every level after the first adds at most a third of level 0's bytes.
    let rows = (UPLOAD_BAND_BYTES * 3 / 4 / rgba_len(width, 1).max(1)) as u32;
    (rows / align * align)
        .max(align)
        .min(height.next_multiple_of(align).max(align))
}

/// Eternal: fills every mip level of an image a band of level-0 rows at a
/// time through one staging buffer, each band waited on before the next is
/// written, so its maker never holds a whole level. A server pack's
/// 16384x16384 block atlas held its 1 GB level 0, then its 256 MB level 1,
/// for their uploads.
pub struct LevelBands {
    staging: rhi::backend::Buffer,
    image: rhi::backend::TextureHandle,
    width: u32,
    mip_levels: u32,
    /// A band went up: only the first may discard the image's contents.
    started: bool,
}

impl LevelBands {
    /// Room for `band_rows` level-0 rows of `width` texels and the rows of
    /// every smaller level under them.
    pub fn try_new(
        device: &rhi::backend::Device,
        image: rhi::backend::TextureHandle,
        mip_levels: u32,
        width: u32,
        band_rows: u32,
        label: &str,
    ) -> Result<Self, String> {
        let bytes: usize = (0..mip_levels)
            .map(|level| rgba_len(width >> level, band_rows >> level))
            .sum();
        let staging = rhi::backend::Buffer::try_dedicated(
            device,
            label,
            bytes as u64,
            rhi::BufferUsages::COPY_SRC,
            rhi::MemoryLocation::staging(),
        )?;
        Ok(Self {
            staging,
            image,
            width,
            mip_levels,
            started: false,
        })
    }

    /// Uploads the band of level-0 rows starting at `first_row`: `levels[l]`
    /// is level `l`'s rows from `first_row >> l`, its whole width, as many
    /// as it holds. Bands come top to bottom.
    pub fn upload(
        &mut self,
        device: &rhi::backend::Device,
        first_row: u32,
        levels: &[Vec<u8>],
    ) -> Result<(), String> {
        debug_assert_eq!(levels.len(), self.mip_levels as usize);
        let mut copies = Vec::with_capacity(levels.len());
        let mut offset = 0;
        for (level, pixels) in (0..).zip(levels) {
            let width = self.width >> level;
            let rows = (pixels.len() / rgba_len(width, 1)) as u32;
            if rows == 0 {
                continue;
            }
            self.staging.write_at(offset, pixels);
            copies.push(rhi::TexelCopy {
                buffer_offset: offset as u64,
                mip_level: level,
                layer: 0,
                origin: [0, first_row >> level],
                width,
                height: rows,
            });
            offset += pixels.len();
        }
        let range = rhi::TextureRange {
            mips: self.mip_levels,
            ..rhi::TextureRange::BASE
        };
        let from = if std::mem::replace(&mut self.started, true) {
            rhi::TextureUse::ShaderRead
        } else {
            rhi::TextureUse::Undefined
        };
        let image = self.image;
        let transition = |from, to| rhi::backend::TextureTransition {
            texture: image,
            range,
            from,
            to,
        };
        device.try_submit(|encoder| {
            encoder.transition_textures(&[transition(from, rhi::TextureUse::CopyDst)]);
            if !copies.is_empty() {
                encoder.copy_buffer_to_texture(self.staging.handle(), image, &copies);
            }
            encoder.transition_textures(&[transition(
                rhi::TextureUse::CopyDst,
                rhi::TextureUse::ShaderRead,
            )]);
        })
    }

    pub fn destroy(self, device: &rhi::backend::Device) {
        self.staging.destroy(device);
    }
}

/// Base level copies of `layers` layers, each `layer_bytes` after the last.
pub fn layer_copies(width: u32, height: u32, layers: u32, layer_bytes: u64) -> Vec<rhi::TexelCopy> {
    (0..layers)
        .map(|layer| rhi::TexelCopy {
            buffer_offset: layer_bytes * u64::from(layer),
            mip_level: 0,
            layer,
            origin: [0, 0],
            width,
            height,
        })
        .collect()
}

/// Blits `frame`, a colour attachment between passes, into `dst` (scaled to
/// `dst_size`), leaving `dst` for shaders to read and `frame` for the next
/// pass.
pub fn copy_frame(
    encoder: &rhi::backend::CommandEncoder,
    frame: rhi::backend::TextureHandle,
    frame_size: [u32; 2],
    dst: rhi::backend::TextureHandle,
    dst_size: [u32; 2],
) {
    use rhi::TextureUse;
    use rhi::backend::TextureTransition;
    encoder.transition_textures(&[
        TextureTransition::color(frame, TextureUse::ColorAttachment, TextureUse::CopySrc),
        TextureTransition::color(dst, TextureUse::Undefined, TextureUse::CopyDst),
    ]);
    encoder.blit(
        frame,
        dst,
        &rhi::Blit {
            src_level: 0,
            src_size: frame_size,
            dst_level: 0,
            dst_size,
            layers: 1,
        },
    );
    encoder.transition_textures(&[
        TextureTransition::color(dst, TextureUse::CopyDst, TextureUse::ShaderRead),
        TextureTransition::color(frame, TextureUse::CopySrc, TextureUse::ColorAttachment),
    ]);
}

pub fn transition_image_to_shader_read(
    device: &rhi::backend::Device,
    image: rhi::backend::TextureHandle,
) {
    device.submit(|encoder| {
        encoder.transition_textures(&[rhi::backend::TextureTransition::color(
            image,
            rhi::TextureUse::Undefined,
            rhi::TextureUse::ShaderRead,
        )]);
    });
}

// Eternal: the PNG loaders are in eternal-resources (2026-12-15 crate split).
#[cfg(test)]
use eternal_resources::png::load_png_reader;
pub use eternal_resources::png::{
    load_asset_png, load_cpu_resource_png, load_resource_png, max_texture_size,
    set_max_texture_size,
};

pub struct PendingImageUpload {
    pub staging_buffer: rhi::backend::BufferHandle,
    pub staging_size: u64,
    pub image: rhi::backend::TextureHandle,
    pub width: u32,
    pub height: u32,
    pub mip_levels: u32,
}

pub fn upload_images_batched(device: &rhi::backend::Device, uploads: &[PendingImageUpload]) {
    if uploads.is_empty() {
        return;
    }
    device.submit(|encoder| {
        for u in uploads {
            record_image_upload(
                encoder,
                u.staging_buffer,
                u.staging_size,
                u.image,
                u.width,
                u.height,
                u.mip_levels,
            );
        }
    });
}

/// The byte offset of texel `(x, y)` in an RGBA8 image `width` texels wide.
pub fn rgba_offset(x: u32, y: u32, width: u32) -> usize {
    (y as usize * width as usize + x as usize) * 4
}

/// The bytes of a `width` x `height` RGBA8 image.
pub fn rgba_len(width: u32, height: u32) -> usize {
    rgba_offset(0, height, width)
}

fn rgba8_bytes(width: u32, height: u32) -> u64 {
    rgba_len(width, height) as u64
}

fn record_image_upload(
    encoder: &rhi::backend::CommandEncoder,
    staging_buffer: rhi::backend::BufferHandle,
    staging_size: u64,
    image: rhi::backend::TextureHandle,
    width: u32,
    height: u32,
    mip_levels: u32,
) {
    let mut buffer_offset = 0u64;
    let copies: Vec<_> = (0..mip_levels)
        .map(|level| {
            let w = (width >> level).max(1);
            let h = (height >> level).max(1);
            let copy = rhi::TexelCopy {
                buffer_offset,
                mip_level: level,
                layer: 0,
                origin: [0, 0],
                width: w,
                height: h,
            };
            buffer_offset += rgba8_bytes(w, h);
            copy
        })
        .collect();

    debug_assert_eq!(
        buffer_offset, staging_size,
        "staging buffer ({staging_size} bytes) must hold exactly all {mip_levels} mip levels \
         ({buffer_offset} bytes); a mismatch would copy out of bounds"
    );

    encoder.upload_texture(
        staging_buffer,
        image,
        rhi::TextureRange {
            mips: mip_levels,
            ..rhi::TextureRange::BASE
        },
        &copies,
    );
}

#[cfg(test)]
mod tests {
    use super::{UPLOAD_BAND_BYTES, level_band_rows, load_png_reader, rgba_len, rgba_offset};

    /// Eternal: a band of every level of a 16384-wide atlas stays within the
    /// staging budget and starts on a row of the smallest level; a small
    /// image stages no more rows than it has.
    #[test]
    fn level_bands_fit_the_staging_budget() {
        let rows = level_band_rows(16384, 16384, 5);
        assert_eq!(rows % 16, 0);
        let bytes: usize = (0..5).map(|l| rgba_len(16384 >> l, rows >> l)).sum();
        assert!(bytes <= UPLOAD_BAND_BYTES, "{bytes}");
        assert!(bytes > UPLOAD_BAND_BYTES / 2, "{bytes}");
        assert_eq!(level_band_rows(256, 48, 5), 48);
        assert_eq!(level_band_rows(1 << 24, 64, 1), 1);
    }

    /// A 32768-wide atlas, which the device limit allows, has offsets past
    /// `u32::MAX`.
    #[test]
    fn rgba_offsets_reach_past_u32() {
        assert_eq!(rgba_len(32768, 32768), 1 << 32);
        assert_eq!(rgba_offset(1, 32767, 32768), (32767 * 32768 + 1) * 4);
    }

    /// An image fits up to the device's texture size on either axis.
    #[test]
    fn png_limit_is_the_device_texture_size() {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
        encoder.set_color(png::ColorType::Grayscale);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[127; 4])
            .unwrap();

        let (pixels, width, height) = load_png_reader(bytes.as_slice(), "fixture", 2).unwrap();
        assert_eq!((width, height, pixels.len()), (2, 2, 16));
        assert!(load_png_reader(bytes.as_slice(), "fixture", 1).is_none());
    }
}

/// Eternal: textures and their bind groups no longer drawn with, freed once
/// every frame that might still read them has finished on the GPU, in place
/// of waiting for the GPU to go idle (which stalls the CPU and leaves the
/// GPU with nothing queued).
///
/// Frames are counted as they're submitted ([`Self::submitted`]). Each frame
/// begins by waiting on the fence of the frame `MAX_FRAMES_IN_FLIGHT`
/// submissions back, and one queue finishes its work in order, so once
/// `MAX_FRAMES_IN_FLIGHT` more frames have gone out, a frame beginning has
/// seen every frame from before the retirement finish. A frame that gives up
/// before submitting counts for nothing.
#[derive(Default)]
pub struct Retired {
    submitted: u64,
    /// What to free, and the submitted count that frees it.
    items: Vec<(u64, rhi::backend::Texture, rhi::backend::BindGroup)>,
    // Eternal: anything else that is freed the same way, as a closure.
    deferred: Vec<(u64, DeferredFree)>,
}

type DeferredFree = Box<dyn FnOnce(&rhi::backend::Device)>;

impl Retired {
    pub fn retire(&mut self, texture: rhi::backend::Texture, group: rhi::backend::BindGroup) {
        // One frame to spare.
        let free_at = self.submitted + MAX_FRAMES_IN_FLIGHT as u64 + 1;
        self.items.push((free_at, texture, group));
    }

    /// Eternal: runs `free` once no frame in flight can still read what it
    /// frees, for resources that aren't a texture and a group.
    pub fn defer(&mut self, free: impl FnOnce(&rhi::backend::Device) + 'static) {
        let free_at = self.submitted + MAX_FRAMES_IN_FLIGHT as u64 + 1;
        self.deferred.push((free_at, Box::new(free)));
    }

    /// A frame went to the GPU.
    pub fn submitted(&mut self) {
        self.submitted += 1;
    }

    /// Frees what no frame in flight can still read. Runs as a frame begins,
    /// after its fence.
    pub fn tick(&mut self, device: &rhi::backend::Device) {
        let submitted = self.submitted;
        for (_, texture, group) in self.items.extract_if(.., |item| item.0 <= submitted) {
            texture.destroy(device);
            group.destroy(device);
        }
        for (_, free) in self.deferred.extract_if(.., |item| item.0 <= submitted) {
            free(device);
        }
    }

    /// Frees everything, once the GPU is idle.
    pub fn destroy_all(&mut self, device: &rhi::backend::Device) {
        for (_, texture, group) in self.items.drain(..) {
            texture.destroy(device);
            group.destroy(device);
        }
        for (_, free) in self.deferred.drain(..) {
            free(device);
        }
    }
}

#[cfg(test)]
mod retired_tests {
    use super::*;

    /// The submitted count at which something retired now is freed.
    fn free_at(retired: &Retired) -> u64 {
        retired.submitted + MAX_FRAMES_IN_FLIGHT as u64 + 1
    }

    #[test]
    fn waits_out_every_frame_in_flight() {
        let mut retired = Retired::default();
        for _ in 0..5 {
            retired.submitted();
        }
        // Frames 3, 4 and 5 may be in flight when something is retired.
        // Frame 9 beginning waits on frame 6's fence, past all of them.
        assert_eq!(free_at(&retired), 5 + MAX_FRAMES_IN_FLIGHT as u64 + 1);
        assert!(free_at(&retired) - MAX_FRAMES_IN_FLIGHT as u64 > 5);
    }
}

/// Eternal: texture uploads recorded on the frame's own command buffer, for
/// textures made or changed during play (skins, heads, maps, the face
/// atlas). [`upload_image`] submits on its own and waits on a fence, which
/// holds the CPU until the GPU has finished every frame queued before it:
/// about a millisecond in a light scene, 5-15 with a shader pack, each time
/// one arrived.
///
/// [`Self::queue_new`] and [`Self::queue_rewrite`] keep the pixels;
/// [`Self::record`] writes them into this frame's staging buffer and records
/// the copies before any pass, so a texture made since the last frame is
/// ready to sample before anything draws with it. Load-time paths keep the
/// blocking upload, which leaves the texture ready at once.
///
/// What a caller owes: a queued texture isn't drawn with outside the frame
/// that records it (the frame's passes come after the copies), and it is
/// freed through [`Retired`], which outlasts the next frame, never at once.
pub struct TextureUploads {
    pending: Vec<QueuedUpload>,
    /// Recorded on a frame that hasn't gone to the GPU yet; queued again if
    /// it never does.
    recorded: Vec<QueuedUpload>,
    /// One per frame in flight, grown to the most a frame has staged. A
    /// frame's buffer is free again once its fence has signalled, as the
    /// atlas's animation staging is.
    staging: Vec<Option<rhi::backend::Buffer>>,
    /// Eternal: when a frame last staged anything, so the buffers, sized to
    /// the biggest burst (a server's skins on joining, a wall of maps), go
    /// back once uploads go quiet instead of staying at that size.
    last_staged: std::time::Instant,
}

/// A whole base level of an RGBA8 texture, waiting for the next frame.
struct QueuedUpload {
    image: rhi::backend::TextureHandle,
    /// The texture's first upload: it holds nothing yet, so its contents may
    /// be discarded and nothing has sampled it.
    fresh: bool,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
}

/// Eternal: the smallest staging buffer a frame of texture uploads makes:
/// a few skins' or maps' worth, so the first ones don't grow it one by one.
const MIN_UPLOAD_STAGING: u64 = 256 << 10;

/// Eternal: how long uploads must be quiet before the staging buffers are
/// freed (made again by the next upload), as the chunk and distant terrain
/// staging buffers shrink.
const UPLOAD_STAGING_IDLE: std::time::Duration = std::time::Duration::from_secs(8);

impl Default for TextureUploads {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
            recorded: Vec::new(),
            staging: (0..MAX_FRAMES_IN_FLIGHT).map(|_| None).collect(),
            last_staged: std::time::Instant::now(),
        }
    }
}

impl TextureUploads {
    /// [`create_sampled_texture`] without the wait: the texture is made now
    /// and filled by the next frame's [`Self::record`].
    pub fn create_sampled_texture(
        &mut self,
        device: &rhi::backend::Device,
        label: &str,
        pixels: &[u8],
        width: u32,
        height: u32,
    ) -> rhi::backend::Texture {
        let texture =
            rhi::backend::Texture::new(device, &sampled_texture_desc(label, width, height));
        self.queue_new(texture.handle(), pixels.to_vec(), width, height);
        texture
    }

    /// The first contents of `image`, made with [`sampled_texture_desc`] and
    /// never uploaded to.
    pub fn queue_new(
        &mut self,
        image: rhi::backend::TextureHandle,
        pixels: Vec<u8>,
        width: u32,
        height: u32,
    ) {
        self.push(QueuedUpload {
            image,
            fresh: true,
            pixels,
            width,
            height,
        });
    }

    /// New contents for the whole of `image`, which earlier frames may be
    /// sampling: they finish with the old ones first, as the queue runs in
    /// order.
    pub fn queue_rewrite(
        &mut self,
        image: rhi::backend::TextureHandle,
        pixels: Vec<u8>,
        width: u32,
        height: u32,
    ) {
        self.push(QueuedUpload {
            image,
            fresh: false,
            pixels,
            width,
            height,
        });
    }

    /// Queues `upload`, in place of one still waiting for the same image:
    /// only the last contents need copying, and one image may not be in two
    /// layouts in one barrier. A first upload stays first.
    fn push(&mut self, upload: QueuedUpload) {
        debug_assert_eq!(upload.pixels.len(), rgba_len(upload.width, upload.height));
        match self.pending.iter_mut().find(|u| u.image == upload.image) {
            Some(queued) => {
                let fresh = queued.fresh || upload.fresh;
                *queued = upload;
                queued.fresh = fresh;
            }
            None => self.pending.push(upload),
        }
    }

    /// Whether anything waits for the next frame.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty() && self.recorded.is_empty()
    }

    /// Records every queued upload on `encoder`, frame `frame`'s, whose fence
    /// has been waited on. Runs before the frame's first pass, so whatever
    /// it draws samples the new contents.
    pub fn record(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
    ) {
        self.requeue_recorded();
        let frames = self.staging.len();
        let slot = &mut self.staging[frame % frames];
        if self.pending.is_empty() {
            // This frame's fence has signalled, so its buffer is idle.
            if self.last_staged.elapsed() >= UPLOAD_STAGING_IDLE
                && let Some(old) = slot.take()
            {
                old.destroy(device);
            }
            return;
        }
        self.last_staged = std::time::Instant::now();
        let bytes: u64 = self.pending.iter().map(|u| u.pixels.len() as u64).sum();
        if slot.as_ref().is_none_or(|buffer| buffer.size() < bytes) {
            // This frame's fence has signalled, so its buffer is idle.
            if let Some(old) = slot.take() {
                old.destroy(device);
            }
            match rhi::backend::Buffer::try_new(
                device,
                "texture_upload_staging",
                bytes.next_power_of_two().max(MIN_UPLOAD_STAGING),
                rhi::BufferUsages::COPY_SRC,
                rhi::MemoryLocation::staging(),
            ) {
                Ok(buffer) => *slot = Some(buffer),
                Err(error) => {
                    // Kept for the next frame; what it fills draws blank
                    // until then rather than crashing the game.
                    tracing::warn!("texture uploads wait a frame: {error}");
                    return;
                }
            }
        }
        let Some(staging) = slot.as_mut() else {
            return;
        };
        let transition = |upload: &QueuedUpload, from, to| rhi::backend::TextureTransition {
            texture: upload.image,
            range: rhi::TextureRange::BASE,
            from,
            to,
        };
        let to_copy: Vec<_> = self
            .pending
            .iter()
            .map(|upload| {
                let from = if upload.fresh {
                    rhi::TextureUse::Undefined
                } else {
                    rhi::TextureUse::ShaderRead
                };
                transition(upload, from, rhi::TextureUse::CopyDst)
            })
            .collect();
        encoder.transition_textures(&to_copy);
        let mut offset = 0usize;
        for upload in &self.pending {
            staging.write_at(offset, &upload.pixels);
            encoder.copy_buffer_to_texture(
                staging.handle(),
                upload.image,
                &[rhi::TexelCopy {
                    buffer_offset: offset as u64,
                    mip_level: 0,
                    layer: 0,
                    origin: [0, 0],
                    width: upload.width,
                    height: upload.height,
                }],
            );
            // RGBA8 rows: every offset stays a multiple of the texel size.
            offset += upload.pixels.len();
        }
        let to_read: Vec<_> = self
            .pending
            .iter()
            .map(|upload| {
                transition(
                    upload,
                    rhi::TextureUse::CopyDst,
                    rhi::TextureUse::ShaderRead,
                )
            })
            .collect();
        encoder.transition_textures(&to_read);
        self.recorded = std::mem::take(&mut self.pending);
    }

    /// A frame that recorded copies and never went out: they go again,
    /// before what was queued since.
    fn requeue_recorded(&mut self) {
        if self.recorded.is_empty() {
            return;
        }
        let newer = std::mem::replace(&mut self.pending, std::mem::take(&mut self.recorded));
        for upload in newer {
            self.push(upload);
        }
    }

    /// The frame that recorded the copies went to the GPU.
    pub fn submitted(&mut self) {
        self.recorded.clear();
    }

    /// Frees the staging buffers, once the GPU is idle. What was still
    /// queued is dropped with them.
    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        self.pending.clear();
        self.recorded.clear();
        for buffer in self.staging.iter_mut().filter_map(Option::take) {
            buffer.destroy(device);
        }
    }
}

#[cfg(test)]
mod texture_upload_tests {
    use super::*;

    /// A texture rewritten before its first upload was recorded uploads once,
    /// with the last pixels, still from nothing.
    #[test]
    fn a_rewrite_joins_the_upload_waiting() {
        let mut uploads = TextureUploads::default();
        let image = rhi::backend::TextureHandle::default();
        uploads.queue_new(image, vec![1; rgba_len(2, 2)], 2, 2);
        uploads.queue_rewrite(image, vec![2; rgba_len(2, 2)], 2, 2);
        assert_eq!(uploads.pending.len(), 1);
        assert!(uploads.pending[0].fresh);
        assert_eq!(uploads.pending[0].pixels[0], 2);
    }

    /// Copies a frame recorded but never submitted go again, merged with what
    /// was queued since.
    #[test]
    fn unsubmitted_copies_are_queued_again() {
        let mut uploads = TextureUploads::default();
        let image = rhi::backend::TextureHandle::default();
        uploads.recorded.push(QueuedUpload {
            image,
            fresh: true,
            pixels: vec![1; 4],
            width: 1,
            height: 1,
        });
        uploads.queue_rewrite(image, vec![3; 4], 1, 1);
        uploads.requeue_recorded();
        assert_eq!(uploads.pending.len(), 1);
        assert!(uploads.pending[0].fresh);
        assert_eq!(uploads.pending[0].pixels[0], 3);
        assert!(!uploads.is_empty());
    }
}
