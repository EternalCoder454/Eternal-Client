//! Eternal: emissive textures. OptiFine's `optifine/emissive.properties`
//! (`suffix.emissive=_e`) names a suffix; a block sprite `x` with an `x_e`
//! sprite in the pack gets that sprite drawn over its faces at full
//! brightness. The sprites are packed into the block atlas beside the
//! connected-texture tiles.

use super::properties::parse_lines;

/// The emissive suffix an `emissive.properties` file names, if any.
pub fn parse_suffix(text: &str) -> Option<String> {
    let suffix = parse_lines(text).remove("suffix.emissive")?;
    let suffix = suffix.trim();
    (!suffix.is_empty()).then(|| suffix.to_string())
}

/// The resource path of the emissive sprite for the texture at `path`
/// (`textures/block/x.png`), as namespace-less text.
pub fn emissive_path(path: &str, suffix: &str) -> Option<String> {
    let stem = path.strip_suffix(".png")?;
    (!stem.ends_with(suffix)).then(|| format!("{stem}{suffix}.png"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_suffix_comes_from_emissive_properties() {
        assert_eq!(parse_suffix("suffix.emissive=_e\n"), Some("_e".into()));
        assert_eq!(
            parse_suffix("# c\nsuffix.emissive = _glow"),
            Some("_glow".into())
        );
        assert_eq!(parse_suffix("suffix.emissive="), None);
        assert_eq!(parse_suffix("other=1"), None);
    }

    #[test]
    fn a_sprite_names_its_emissive_one() {
        assert_eq!(
            emissive_path("textures/block/ore.png", "_e").as_deref(),
            Some("textures/block/ore_e.png")
        );
        // An emissive sprite has no emissive sprite of its own.
        assert_eq!(emissive_path("textures/block/ore_e.png", "_e"), None);
    }
}
