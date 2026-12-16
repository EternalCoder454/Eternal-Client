//! Decoding a resource pack's PNGs to RGBA (Eternal: from the client's
//! `renderer/util.rs`, 2026-12-15 crate split).

use std::sync::atomic::{AtomicU32, Ordering};

use crate::ResourceId;
use crate::managers::ResourceManager;

pub fn load_resource_png(content: &crate::ResourceContent) -> Option<(Vec<u8>, u32, u32)> {
    load_png_reader(content.open().ok()?, content.id(), max_texture_size())
}

/// An image only ever read on the CPU (a colormap, the cloud grid), which
/// vanilla loads at any size, so no texture limit applies.
pub fn load_cpu_resource_png(content: &crate::ResourceContent) -> Option<(Vec<u8>, u32, u32)> {
    load_png_reader(content.open().ok()?, content.id(), u32::MAX)
}

pub fn load_asset_png(
    resources: &dyn ResourceManager,
    key: &ResourceId,
) -> Option<(Vec<u8>, u32, u32)> {
    load_resource_png(&crate::assets::resource_content(resources, key).ok()?)
}

/// Vanilla `TextureAtlas.maxSupportedTextureSize`, the device's RGBA8 limit,
/// which it reads through the global `RenderSystem.getDevice()`. Unlimited
/// until the device exists.
static MAX_TEXTURE_SIZE: AtomicU32 = AtomicU32::new(u32::MAX);

pub fn set_max_texture_size(size: u32) {
    MAX_TEXTURE_SIZE.store(size, Ordering::Relaxed);
}

pub fn max_texture_size() -> u32 {
    MAX_TEXTURE_SIZE.load(Ordering::Relaxed)
}

/// Decodes a texture no wider or taller than `max_size`, checked before the
/// output is allocated. Vanilla decodes it and then fails at the GPU (a crash
/// when an atlas can't stitch it); here it falls back as a missing texture.
pub fn load_png_reader(
    reader: impl std::io::Read,
    name: impl std::fmt::Display,
    max_size: u32,
) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(reader);
    // Eternal: vanilla (stb_image) never checks PNG checksums; server packs
    // break them on purpose.
    decoder.ignore_checksums(true);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = reader.info().size();
    if width > max_size || height > max_size {
        tracing::error!("Image {name} is {width}x{height}, past the device's {max_size} limit");
        return None;
    }
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;

    let data = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => {
            let pixels = info.width as usize * info.height as usize;
            let mut rgba = Vec::with_capacity(pixels * 4);
            for chunk in buf[..pixels * 3].as_chunks::<3>().0 {
                rgba.extend_from_slice(chunk);
                rgba.push(255);
            }
            rgba
        }
        png::ColorType::GrayscaleAlpha => {
            let pixels = info.width as usize * info.height as usize;
            let mut rgba = Vec::with_capacity(pixels * 4);
            for chunk in buf[..pixels * 2].as_chunks::<2>().0 {
                rgba.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            rgba
        }
        png::ColorType::Grayscale => {
            let pixels = info.width as usize * info.height as usize;
            let mut rgba = Vec::with_capacity(pixels * 4);
            for &g in &buf[..pixels] {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
            rgba
        }
        other => {
            tracing::warn!("Unsupported PNG color type {other:?}: {name}");
            return None;
        }
    };

    Some((data, info.width, info.height))
}
