//! Eternal: image decoding as vanilla does it, shared by the client and
//! shader packs: PNGs with broken checksums still load.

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

/// Eternal: the most an image may decode to, the `image` crate's default
/// (`Limits::default().max_alloc`).
const MAX_DECODED_BYTES: usize = 512 << 20;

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
    // Eternal: the `image` crate's own default cap, which sent this image
    // here; without it, a header claiming 60000x60000 pixels (a server's
    // list icon can) asks for 14 GB and ends the game.
    if reader.output_buffer_size() > MAX_DECODED_BYTES {
        return None;
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG of `width` x `height` RGBA pixels whose only data is a few
    /// bytes, with every checksum zero (wrong), as servers break them.
    fn png_claiming(width: u32, height: u32) -> Vec<u8> {
        let chunk = |out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]| {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&[0; 4]);
        };
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut header = Vec::new();
        header.extend_from_slice(&width.to_be_bytes());
        header.extend_from_slice(&height.to_be_bytes());
        header.extend_from_slice(&[8, 6, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &header);
        // A zlib stream of one stored, empty block: far too little data.
        chunk(
            &mut out,
            b"IDAT",
            &[0x78, 0x01, 0x01, 0x00, 0x00, 0xff, 0xff, 0, 0, 0, 1],
        );
        chunk(&mut out, b"IEND", &[]);
        out
    }

    #[test]
    fn huge_claimed_sizes_are_refused_not_allocated() {
        // 60000 x 60000 x 4 = 14.4 GB: refused before any buffer is made.
        assert!(load_image_bytes(&png_claiming(60_000, 60_000)).is_err());
        assert_eq!(
            png_size_ignoring_checksums(&png_claiming(60_000, 60_000)),
            Some((60_000, 60_000))
        );
    }

    #[test]
    fn small_broken_images_still_fail_cleanly() {
        assert!(load_image_bytes(&png_claiming(4, 4)).is_err());
        assert!(load_image_bytes(b"\x89PNG\r\n\x1a\n").is_err());
        assert!(load_image_bytes(&[]).is_err());
    }
}
