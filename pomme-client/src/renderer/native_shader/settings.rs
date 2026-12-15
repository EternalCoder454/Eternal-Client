//! Eternal: the native shader's settings, saved with the other options
//! (`ui::menu::Settings::native_shader`). The Style is chosen by picking
//! "Eternal Classic" or "Eternal Vivid" in the Shaders tab's pack selector;
//! switching it applies that style's defaults (`NativeShaderSettings::
//! for_style`) to the toggles that have not been touched since. Clean-room:
//! our own design. GPL-3.0-or-later.

use serde::{Deserialize, Serialize};

/// The built-in entries the pack selector cycles through, before the zips.
pub const CLASSIC_NAME: &str = "Eternal Classic";
pub const VIVID_NAME: &str = "Eternal Vivid";
pub const BUILT_IN: [&str; 2] = [CLASSIC_NAME, VIVID_NAME];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// Stylized vanilla+: blocky clouds, clear water, warm cozy light.
    #[default]
    Classic,
    /// Heavier: fluffy clouds, waves, stronger reflections, aurora.
    Vivid,
}

impl Style {
    /// The style a pack selector entry names, if it is a built-in one.
    pub fn from_entry(name: &str) -> Option<Self> {
        match name {
            CLASSIC_NAME => Some(Self::Classic),
            VIVID_NAME => Some(Self::Vivid),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub fn entry(self) -> &'static str {
        match self {
            Self::Classic => CLASSIC_NAME,
            Self::Vivid => VIVID_NAME,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Low,
    #[default]
    Medium,
    High,
    Ultra,
}

impl Quality {
    pub fn cycle(self) -> Self {
        match self {
            Self::Low => Self::Medium,
            Self::Medium => Self::High,
            Self::High => Self::Ultra,
            Self::Ultra => Self::Low,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Ultra => "Ultra",
        }
    }

    /// The shadow map's side in texels.
    pub fn shadow_resolution(self) -> u32 {
        match self {
            Self::Low => 1024,
            Self::Medium | Self::High => 2048,
            Self::Ultra => 3072,
        }
    }

    /// How far the shadows reach from the eye, in blocks.
    pub fn shadow_distance(self) -> f32 {
        match self {
            Self::Low => 96.0,
            Self::Medium => 128.0,
            Self::High => 160.0,
            Self::Ultra => 224.0,
        }
    }

    /// The soft-shadow filter's taps.
    pub fn shadow_taps(self) -> u32 {
        match self {
            Self::Low => 8,
            Self::Medium => 12,
            Self::High => 16,
            Self::Ultra => 24,
        }
    }
}

/// Eternal: when the shadow map is redrawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShadowUpdates {
    /// Every frame.
    EveryFrame,
    /// Only when the view, the sun, the terrain or the wind changed (the
    /// default: same pixels when still, far less shadow work).
    #[default]
    Smart,
    /// Smart, and at most every other frame while the eye drifts.
    HalfRate,
}

impl ShadowUpdates {
    pub fn cycle(self) -> Self {
        match self {
            Self::EveryFrame => Self::Smart,
            Self::Smart => Self::HalfRate,
            Self::HalfRate => Self::EveryFrame,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::EveryFrame => "Every Frame",
            Self::Smart => "Smart",
            Self::HalfRate => "Half Rate",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloudStyle {
    Off,
    #[default]
    A,
    B,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WaterStyle {
    #[default]
    A,
    B,
}

/// Every option the native shader has; wave 1 draws with `quality` and
/// `shadows` and carries the rest for the passes that arrive later.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NativeShaderSettings {
    pub style: Style,
    pub quality: Quality,
    pub cloud_style: CloudStyle,
    pub water_style: WaterStyle,
    /// Eternal: how often the shadow map is redrawn.
    pub shadow_updates: ShadowUpdates,
    pub shadows: bool,
    pub reflections: bool,
    pub volumetric_fog: bool,
    pub bloom: bool,
    /// Eternal: screen-space light shafts towards the sun or moon.
    pub light_shafts: bool,
    pub glowing_ores: bool,
    pub integrated_pbr: bool,
    pub waving_foliage: bool,
    pub colored_lighting: bool,
    pub aurora: bool,
    pub gtao: bool,
    pub taa: bool,
}

impl Default for NativeShaderSettings {
    fn default() -> Self {
        Self::for_style(Style::Classic)
    }
}

impl NativeShaderSettings {
    /// `style`'s defaults.
    pub fn for_style(style: Style) -> Self {
        let vivid = style == Style::Vivid;
        Self {
            style,
            quality: Quality::Medium,
            cloud_style: if vivid { CloudStyle::B } else { CloudStyle::A },
            water_style: if vivid { WaterStyle::B } else { WaterStyle::A },
            shadow_updates: ShadowUpdates::Smart,
            shadows: true,
            reflections: vivid,
            volumetric_fog: vivid,
            bloom: true,
            light_shafts: true,
            glowing_ores: true,
            integrated_pbr: true,
            waving_foliage: true,
            colored_lighting: true,
            aurora: vivid,
            gtao: vivid,
            taa: false,
        }
    }

    /// These settings drawing as `style`: its defaults for everything but
    /// what the player chose that is not style-bound (quality, shadows).
    pub fn with_style(self, style: Style) -> Self {
        if self.style == style {
            return self;
        }
        Self {
            quality: self.quality,
            shadows: self.shadows,
            shadow_updates: self.shadow_updates,
            ..Self::for_style(style)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entries_round_trip_to_styles() {
        for style in [Style::Classic, Style::Vivid] {
            assert_eq!(Style::from_entry(style.entry()), Some(style));
        }
        assert_eq!(Style::from_entry("Something.zip"), None);
    }

    #[test]
    fn switching_style_keeps_quality_and_shadows() {
        let mut s = NativeShaderSettings::for_style(Style::Classic);
        s.quality = Quality::Ultra;
        s.shadows = false;
        let v = s.with_style(Style::Vivid);
        assert_eq!(v.style, Style::Vivid);
        assert_eq!(v.quality, Quality::Ultra);
        assert!(!v.shadows);
        assert_eq!(v.cloud_style, CloudStyle::B);
        assert!(v.aurora && !NativeShaderSettings::default().aurora);
    }

    #[test]
    fn old_saves_load_with_defaults() {
        let loaded: NativeShaderSettings = serde_json::from_str("{\"quality\":\"high\"}").unwrap();
        assert_eq!(loaded.quality, Quality::High);
        assert!(loaded.shadows);
    }

    #[test]
    fn quality_scales_the_shadow_map() {
        assert_eq!(Quality::Low.shadow_resolution(), 1024);
        assert_eq!(Quality::Ultra.shadow_distance(), 224.0);
        assert_eq!(Quality::High.shadow_taps(), 16);
    }
}
