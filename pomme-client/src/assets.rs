#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AssetId<'a> {
    pub namespace: &'a str,
    pub path: &'a str,
}

impl<'a> AssetId<'a> {
    pub fn parse(value: &'a str) -> Self {
        match value.split_once(':') {
            Some((namespace, path)) if !namespace.is_empty() && !path.is_empty() => {
                Self { namespace, path }
            }
            _ => Self {
                namespace: "minecraft",
                path: value,
            },
        }
    }

    pub fn resource_id(
        self,
        category: &str,
        suffix: &str,
    ) -> Result<crate::resources::ResourceId, crate::resources::ResourceError> {
        crate::resources::ResourceId::from_parts(
            self.namespace,
            &format!("{category}/{}{suffix}", self.path),
        )
    }

    pub fn canonical(self) -> String {
        if self.namespace == "minecraft" {
            self.path.to_string()
        } else {
            format!("{}:{}", self.namespace, self.path)
        }
    }
}

/// `Identifier.toString` omits the default namespace, so ids written either
/// way compare equal once stripped.
pub(crate) fn strip_default_namespace(value: &str) -> &str {
    value.strip_prefix("minecraft:").unwrap_or(value)
}

pub fn load_image_bytes(bytes: &[u8]) -> Result<image::DynamicImage, image::ImageError> {
    let decoded = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()?
        .decode();
    // Eternal: a PNG with broken chunk checksums, read as vanilla reads it.
    match decoded {
        Err(error) if is_png(bytes) => png_ignoring_checksums(bytes).ok_or(error),
        decoded => decoded,
    }
}

/// Eternal: whether `bytes` start with the PNG signature.
pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

/// Eternal: a PNG's size, read past broken chunk checksums.
pub fn png_size_ignoring_checksums(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.ignore_checksums(true);
    Some(decoder.read_info().ok()?.info().size())
}

/// Eternal: decodes a PNG whose chunk CRCs (or zlib checksum) are wrong.
/// Vanilla reads textures with stb_image, which never checks them, so
/// server packs (Wynncraft's, Minehut's) break the checksums on purpose to
/// stop other tools from opening their images; vanilla shows them anyway.
fn png_ignoring_checksums(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.ignore_checksums(true);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let (width, height) = (info.width, info.height);
    use image::DynamicImage as Image;
    Some(match info.color_type {
        png::ColorType::Rgba => Image::ImageRgba8(image::RgbaImage::from_raw(width, height, buf)?),
        png::ColorType::Rgb => Image::ImageRgb8(image::RgbImage::from_raw(width, height, buf)?),
        png::ColorType::GrayscaleAlpha => {
            Image::ImageLumaA8(image::GrayAlphaImage::from_raw(width, height, buf)?)
        }
        png::ColorType::Grayscale => {
            Image::ImageLuma8(image::GrayImage::from_raw(width, height, buf)?)
        }
        png::ColorType::Indexed => return None,
    })
}

pub fn resource_content(
    resources: &dyn crate::resources::ResourceManager,
    id: &crate::resources::ResourceId,
) -> std::io::Result<crate::resources::ResourceContent> {
    resources
        .get_resource(id)?
        .map(|resource| resource.content().clone())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("missing resource {id}"),
            )
        })
}

pub fn load_resource_image(
    resources: &dyn crate::resources::ResourceManager,
    id: &crate::resources::ResourceId,
) -> Result<image::DynamicImage, image::ImageError> {
    use std::io::Read;
    let content = resource_content(resources, id).map_err(image::ImageError::IoError)?;
    let mut bytes = Vec::new();
    content
        .open()
        .map_err(|error| image::ImageError::IoError(std::io::Error::other(error)))?
        .read_to_end(&mut bytes)
        .map_err(image::ImageError::IoError)?;
    load_image_bytes(&bytes)
}

#[cfg(test)]
mod png_checksum_tests {
    /// Eternal: a server pack's PNG with a broken chunk CRC still decodes,
    /// as vanilla reads it.
    #[test]
    fn a_png_with_broken_checksums_still_reads() {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(2, 3, image::Rgba([10, 20, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        // IHDR's CRC sits after the signature (8), the length and type (8)
        // and the 13 data bytes.
        bytes[8 + 8 + 13] ^= 0xFF;
        assert!(
            image::load_from_memory(&bytes).is_err(),
            "the image crate checks CRCs"
        );
        let decoded = super::load_image_bytes(&bytes).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 3));
        assert_eq!(decoded.get_pixel(1, 2).0, [10, 20, 30, 255]);
        assert_eq!(super::png_size_ignoring_checksums(&bytes), Some((2, 3)));
    }
}
