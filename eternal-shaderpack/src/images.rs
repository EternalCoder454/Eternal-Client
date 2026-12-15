//! Eternal: Iris custom images, `image.<name> = <samplerName> <format>
//! <internalFormat> <pixelType> <clear> <relative> <w> <h> [<d>]` in
//! `shaders.properties`. Parsed only: the renderer gives them no storage yet,
//! so `imageStore` is dropped and reads give zero (see `glsl::translate`).

/// One `image.<name>` declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageDecl {
    /// The image uniform's name (`voxel_img`).
    pub name: String,
    /// The sampler that reads it (`voxelSampler`).
    pub sampler: String,
    pub format: String,
    pub internal_format: String,
    pub pixel_type: String,
    /// Cleared at the start of every frame.
    pub clear: bool,
    /// `width` and `height` are fractions of the screen's.
    pub relative: bool,
    pub width: f32,
    pub height: f32,
    /// Present for a 3D image.
    pub depth: Option<u32>,
}

impl ImageDecl {
    #[allow(dead_code)] // read once images have storage
    pub fn is_3d(&self) -> bool {
        self.depth.is_some()
    }
}

/// The declarations among `ordered` properties, in file order. Malformed
/// ones are skipped.
pub fn parse(ordered: &[(String, String)]) -> Vec<ImageDecl> {
    ordered
        .iter()
        .filter_map(|(key, value)| parse_one(key.strip_prefix("image.")?, value))
        .collect()
}

fn parse_one(name: &str, value: &str) -> Option<ImageDecl> {
    let f: Vec<&str> = value.split_whitespace().collect();
    if f.len() < 8 {
        return None;
    }
    let flag = |s: &str| s.eq_ignore_ascii_case("true");
    Some(ImageDecl {
        name: name.to_owned(),
        sampler: f[0].to_owned(),
        format: f[1].to_owned(),
        internal_format: f[2].to_owned(),
        pixel_type: f[3].to_owned(),
        clear: flag(f[4]),
        relative: flag(f[5]),
        width: f[6].parse().ok()?,
        height: f[7].parse().ok()?,
        depth: match f.get(8) {
            Some(d) => Some(d.parse().ok()?),
            None => None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(lines: &[(&str, &str)]) -> Vec<(String, String)> {
        lines
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn a_3d_image_declaration_parses() {
        let images = parse(&props(&[
            (
                "image.voxel_img",
                "voxelSampler red_integer r8ui unsigned_int true false 192 96 192",
            ),
            ("other", "x"),
        ]));
        assert_eq!(images.len(), 1);
        let i = &images[0];
        assert_eq!(
            (i.name.as_str(), i.sampler.as_str()),
            ("voxel_img", "voxelSampler")
        );
        assert_eq!(i.internal_format, "r8ui");
        assert!(i.clear && !i.relative && i.is_3d());
        assert_eq!((i.width, i.height, i.depth), (192.0, 96.0, Some(192)));
    }

    #[test]
    fn a_2d_relative_image_has_no_depth_and_bad_lines_are_skipped() {
        let images = parse(&props(&[
            (
                "image.a",
                "aSampler rgba rgba16f half_float false true 0.5 0.5",
            ),
            ("image.b", "too short"),
        ]));
        assert_eq!(images.len(), 1);
        assert!(images[0].relative && !images[0].is_3d());
    }
}
