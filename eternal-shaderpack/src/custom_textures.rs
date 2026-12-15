//! Eternal: a pack's `texture.noise` and `texture.<stage>.<sampler>`
//! properties, the images Iris and OptiFine bind in place of `noisetex` or a
//! buffer for one stage. Our own code from the documented format.

use super::ShaderPack;

/// A decoded RGBA8 image from a pack.
#[derive(Clone, Debug)]
pub struct PackImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// One `texture.<stage>.<sampler>` entry: `stage` is `gbuffers`, `composite`,
/// `deferred`, `prepare` or `shadow`.
#[derive(Clone, Debug)]
pub struct StageTexture {
    pub stage: String,
    pub sampler: String,
    pub image: PackImage,
}

#[derive(Clone, Debug, Default)]
pub struct CustomTextures {
    pub noise: Option<PackImage>,
    pub stages: Vec<StageTexture>,
}

/// The stage and sampler of a `texture.<stage>.<sampler>` key, or `None` for
/// `texture.noise` and anything else.
fn stage_key(key: &str) -> Option<(&str, &str)> {
    let rest = key.strip_prefix("texture.")?;
    let (stage, sampler) = rest.split_once('.')?;
    (!sampler.contains('.')).then_some((stage, sampler))
}

/// A property's path without the optional `<type> <path>` or dimension
/// words OptiFine allows after it: the first word ending in an image
/// extension.
fn image_path(value: &str) -> Option<&str> {
    value
        .split_whitespace()
        .find(|w| w.to_ascii_lowercase().ends_with(".png"))
}

impl ShaderPack {
    fn decode(&self, path: &str) -> Option<PackImage> {
        let path = path.trim_start_matches('/');
        let bytes = self.source.read_bytes(path)?;
        let image = eternal_image::load_image_bytes(&bytes).ok()?.to_rgba8(); // Eternal
        Some(PackImage {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    }

    /// The pack's `texture.*` images that load.
    pub fn custom_textures(&self) -> CustomTextures {
        let mut out = CustomTextures::default();
        for (key, value) in &self.properties {
            let Some(path) = image_path(value) else {
                continue;
            };
            if key == "texture.noise" {
                out.noise = self.decode(path);
            } else if let Some((stage, sampler)) = stage_key(key)
                && let Some(image) = self.decode(path)
            {
                out.stages.push(StageTexture {
                    stage: stage.to_owned(),
                    sampler: sampler.to_owned(),
                    image,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_split_into_stage_and_sampler() {
        assert_eq!(
            stage_key("texture.deferred.colortex3"),
            Some(("deferred", "colortex3"))
        );
        assert_eq!(stage_key("texture.noise"), None);
        assert_eq!(stage_key("texture.composite.gaux1.extra"), None);
    }

    #[test]
    fn image_path_skips_type_words() {
        assert_eq!(
            image_path("lib/textures/noise.png"),
            Some("lib/textures/noise.png")
        );
        assert_eq!(image_path("TEXTURE_2D RGB 16 16 x.png"), Some("x.png"));
        assert_eq!(
            image_path("minecraft:textures/atlas/blocks.png"),
            Some("minecraft:textures/atlas/blocks.png")
        );
    }
}
