//! Camera overlays, font textures and texture resources.

#[allow(unused_imports)]
use super::*;

/// Eternal: the pictures a [`MenuElement::CameraTexture`] draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CameraTexture {
    PowderSnowOutline,
    SpyglassScope,
    Nausea,
}

/// The full-screen overlays `build_camera_overlay_texture` composes, in
/// [`OverlayUvs`]' order.
pub(super) const CAMERA_OVERLAYS: [ResourceId; 6] = [
    resource_id!("minecraft:textures/misc/vignette.png"),
    resource_id!("minecraft:textures/misc/pumpkinblur.png"),
    resource_id!("minecraft:textures/misc/credits_vignette.png"),
    resource_id!("minecraft:textures/misc/powder_snow_outline.png"),
    resource_id!("minecraft:textures/misc/spyglass_scope.png"),
    resource_id!("minecraft:textures/misc/nausea.png"),
];

/// Each full-screen overlay's UV rect in the image
/// `build_camera_overlay_texture` composes.
pub(super) struct OverlayUvs {
    pub(super) vignette: [f32; 4],
    pub(super) pumpkin: [f32; 4],
    pub(super) credits_vignette: [f32; 4],
    pub(super) powder_snow: [f32; 4],
    pub(super) spyglass: [f32; 4],
    pub(super) nausea: [f32; 4],
}

/// Compose the full-screen overlay textures side by side into one
/// linear-sampled image. Returns the image and each one's UV rect, inset
/// half a texel so filtering never crosses a seam.
pub(super) fn build_camera_overlay_texture(
    resources: &dyn ResourceManager,
) -> (AtlasImage, OverlayUvs) {
    let images = CAMERA_OVERLAYS.map(|id| load_overlay_rgba(resources, &id));
    let w: u32 = images.iter().map(|(_, w, _)| w).sum();
    let h = images.iter().map(|(_, _, h)| *h).max().unwrap_or(1);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let (iw, ih) = (w as f32, h as f32);
    let mut x = 0;
    let [
        vignette,
        pumpkin,
        credits_vignette,
        powder_snow,
        spyglass,
        nausea,
    ] = images.map(|(image, width, height)| {
        blit_image(&mut pixels, w, &image, width, x, 0, width, height);
        let uv = [
            (x as f32 + 0.5) / iw,
            0.5 / ih,
            ((x + width) as f32 - 0.5) / iw,
            (height as f32 - 0.5) / ih,
        ];
        x += width;
        uv
    });
    (
        AtlasImage {
            pixels,
            width: w,
            height: h,
        },
        OverlayUvs {
            vignette,
            pumpkin,
            credits_vignette,
            powder_snow,
            spyglass,
            nausea,
        },
    )
}

/// The gray (R8) and colored glyph atlases' initial pages, one 1x1 page
/// when there are no fonts. They start undefined: nothing samples a texel
/// before a glyph is stitched into it.
pub(super) fn create_font_textures(
    device: &rhi::backend::Device,
    fonts: bool,
) -> Result<(TextureResources, TextureResources), String> {
    let (size, gray_layers, color_layers) = if fonts {
        (
            GLYPH_ATLAS_SIZE,
            INITIAL_GRAYSCALE_FONT_LAYERS,
            INITIAL_COLORED_FONT_LAYERS,
        )
    } else {
        (1, 1, 1)
    };
    let mut gray = create_font_texture(
        device,
        &font_texture_desc(
            "mc_font_atlas",
            rhi::TextureFormat::R8Unorm,
            size,
            gray_layers,
        ),
    )?;
    match create_font_texture(
        device,
        &font_texture_desc(
            "mc_font_color_atlas",
            rhi::TextureFormat::Rgba8Unorm,
            size,
            color_layers,
        ),
    ) {
        Ok(color) => Ok((gray, color)),
        Err(error) => {
            destroy_texture_resources(device, &mut gray);
            Err(error)
        }
    }
}

pub(super) fn create_font_texture(
    device: &rhi::backend::Device,
    desc: &rhi::TextureDesc<'_>,
) -> Result<TextureResources, String> {
    let sampler = rhi::backend::try_create_sampler(device, &rhi::SamplerDesc::NEAREST)?;
    let mut texture = match rhi::backend::Texture::try_new(device, desc) {
        Ok(texture) => TextureResources { sampler, texture },
        Err(error) => {
            sampler.destroy(device);
            return Err(error);
        }
    };
    let handle = texture.texture.handle();
    let ready = device.try_submit(|encoder| {
        encoder.transition_textures(&[pages_transition(
            handle,
            desc.layers,
            rhi::TextureUse::Undefined,
            rhi::TextureUse::ShaderRead,
        )]);
    });
    if let Err(error) = ready {
        destroy_texture_resources(device, &mut texture);
        return Err(error);
    }
    Ok(texture)
}

/// A glyph atlas's first `layers` pages moving from one use to another.
pub(super) fn pages_transition(
    texture: rhi::backend::TextureHandle,
    layers: u32,
    from: rhi::TextureUse,
    to: rhi::TextureUse,
) -> rhi::backend::TextureTransition {
    rhi::backend::TextureTransition {
        texture,
        range: rhi::TextureRange {
            layers,
            ..rhi::TextureRange::BASE
        },
        from,
        to,
    }
}

/// A glyph atlas array of `size`px pages, copyable so it can grow.
pub(super) fn font_texture_desc(
    name: &str,
    format: rhi::TextureFormat,
    size: u32,
    layers: u32,
) -> rhi::TextureDesc<'_> {
    rhi::TextureDesc {
        layers,
        format,
        dimension: rhi::TextureViewDimension::D2Array,
        usage: rhi::TextureUsages::COPY_SRC
            | rhi::TextureUsages::COPY_DST
            | rhi::TextureUsages::TEXTURE_BINDING,
        ..util::sampled_texture_desc(name, size, size)
    }
}

/// Replaces a glyph atlas `texture` with one of `desc`, copying its `kept`
/// pages. Arrays grow by doubling, so this rarely runs. Eternal: the copy is
/// recorded on the frame's `encoder` and the old texture retires once no
/// frame in flight can read it, so nothing waits for the device.
pub(super) fn grow_font_texture(
    device: &rhi::backend::Device,
    encoder: &rhi::backend::CommandEncoder,
    texture: &mut rhi::backend::Texture,
    desc: &rhi::TextureDesc<'_>,
    kept: u32,
    retired: &mut util::Retired,
) -> Result<(), String> {
    let grown = rhi::backend::Texture::try_new(device, desc)?;
    let (old, new) = (texture.handle(), grown.handle());
    encoder.transition_textures(&[
        pages_transition(
            old,
            kept,
            rhi::TextureUse::ShaderRead,
            rhi::TextureUse::CopySrc,
        ),
        pages_transition(
            new,
            desc.layers,
            rhi::TextureUse::Undefined,
            rhi::TextureUse::CopyDst,
        ),
    ]);
    let size = [desc.width, desc.height];
    encoder.blit(
        old,
        new,
        &rhi::Blit {
            src_level: 0,
            src_size: size,
            dst_level: 0,
            dst_size: size,
            layers: kept,
        },
    );
    encoder.transition_textures(&[pages_transition(
        new,
        desc.layers,
        rhi::TextureUse::CopyDst,
        rhi::TextureUse::ShaderRead,
    )]);
    let old = std::mem::replace(texture, grown);
    retired.defer(move |device| old.destroy(device));
    Ok(())
}

pub(super) struct TextureResources {
    pub(super) sampler: rhi::backend::Sampler,
    pub(super) texture: rhi::backend::Texture,
}

impl TextureResources {
    /// The texture and sampler a menu_overlay.frag slot binds.
    pub(super) fn slot(&self) -> (rhi::backend::TextureHandle, rhi::backend::Sampler) {
        (self.texture.handle(), self.sampler)
    }
}

pub(super) fn sprite_texture(
    device: &rhi::backend::Device,
    sprites: &AtlasImage,
) -> rhi::backend::Texture {
    util::create_sampled_texture(
        device,
        "sprite_atlas",
        &sprites.pixels,
        sprites.width,
        sprites.height,
    )
}

pub(super) fn destroy_texture_resources(device: &rhi::backend::Device, res: &mut TextureResources) {
    res.sampler.destroy(device);
    std::mem::take(&mut res.texture).destroy(device);
}
