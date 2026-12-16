#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssetId<'a> {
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
    ) -> Result<crate::ResourceId, crate::ResourceError> {
        crate::ResourceId::from_parts(self.namespace, &format!("{category}/{}{suffix}", self.path))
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
pub fn strip_default_namespace(value: &str) -> &str {
    value.strip_prefix("minecraft:").unwrap_or(value)
}

// Eternal: image decoding lives in `eternal-image`, shared with shader packs.
pub use eternal_image::{load_image_bytes, png_size_ignoring_checksums};

pub fn resource_content(
    resources: &dyn crate::ResourceManager,
    id: &crate::ResourceId,
) -> std::io::Result<crate::ResourceContent> {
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
    resources: &dyn crate::ResourceManager,
    id: &crate::ResourceId,
) -> Result<image::DynamicImage, image::ImageError> {
    let bytes = resource_bytes(resources, id).map_err(image::ImageError::IoError)?;
    load_image_bytes(&bytes)
}

/// Eternal: a resource's bytes, read now; decoding them can then move off
/// the thread the resource manager lives on.
pub fn resource_bytes(
    resources: &dyn crate::ResourceManager,
    id: &crate::ResourceId,
) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let content = resource_content(resources, id)?;
    let mut bytes = Vec::new();
    content
        .open()
        .map_err(std::io::Error::other)?
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod png_checksum_tests {
    /// Eternal: a server pack's PNG with a broken chunk CRC still decodes,
    /// as vanilla reads it.
    #[test]
    fn a_png_with_broken_checksums_still_reads() {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(2, 3, image::Rgba([10, 20, 30, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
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
