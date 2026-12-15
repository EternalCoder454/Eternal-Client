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
