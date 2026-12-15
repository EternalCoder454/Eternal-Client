//! Eternal: the native shader's water pass inputs. The translucent draw
//! reads the lit scene (its alpha is each pixel's distance), the shadow
//! map, the sky parameters and this small buffer: how strong the waves are
//! and whether screen-space reflections run. Clean-room: our own design.
//! GPL-3.0-or-later.

use super::settings::{NativeShaderSettings, Quality, Style, WaterStyle};

/// Mirrors `WaterParams` in `native_water.glsl` (std140).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct WaterParams {
    /// x: 1 for the stronger, more detailed waves; y: 1 when screen-space
    /// reflections run; z: their march steps.
    pub water: [f32; 4],
}

impl WaterParams {
    pub fn new(settings: &NativeShaderSettings) -> Self {
        let rich = settings.water_style == WaterStyle::B;
        Self {
            water: [
                f32::from(u8::from(rich)),
                f32::from(u8::from(screen_space_reflections(settings))),
                16.0,
                0.0,
            ],
        }
    }
}

/// Vivid reflects the terrain unless Reflections is off; Classic does at
/// Medium quality and above (Low reflects the sky only).
pub fn screen_space_reflections(settings: &NativeShaderSettings) -> bool {
    match settings.style {
        Style::Vivid => settings.reflections,
        Style::Classic => settings.quality != Quality::Low,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vivid_reflects_terrain_and_classic_from_medium_quality() {
        let mut vivid = NativeShaderSettings::for_style(Style::Vivid);
        assert!(screen_space_reflections(&vivid));
        vivid.reflections = false;
        assert!(!screen_space_reflections(&vivid));
        let mut classic = NativeShaderSettings::for_style(Style::Classic);
        classic.quality = Quality::Low;
        assert!(!screen_space_reflections(&classic));
        classic.quality = Quality::Medium;
        assert!(screen_space_reflections(&classic));
    }

    #[test]
    fn the_uniform_is_one_vec4() {
        assert_eq!(size_of::<WaterParams>(), 16);
    }
}
