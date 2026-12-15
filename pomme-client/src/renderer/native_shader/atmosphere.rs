//! Eternal: the native shader's sky and clouds. The sky is drawn by the
//! tonemap pass where nothing else is (`native_tonemap.frag`, with
//! `native_atmosphere.glsl`); this file builds the one small uniform that
//! pass reads: the cloud style, the march's step count (scaled by quality)
//! and the cloud layer's height. Clean-room: our own design.
//! GPL-3.0-or-later.

use super::settings::{CloudStyle, NativeShaderSettings, Quality, Style};

/// Mirrors `SkyParams` in `native_atmosphere.glsl` (std140).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SkyParams {
    /// x: 0 no clouds, 1 blocky (Classic), 2 volumetric; y: march steps; z: the
    /// layer's lowest height in blocks; w: its thickness.
    pub cloud: [f32; 4],
    /// x: coverage bias (more is cloudier); y: wind in blocks per second.
    pub sky: [f32; 4],
    /// x, y: the cloud map's width and height in cells (0 when none is loaded).
    pub grid: [f32; 4],
    /// The cloud map, one bit per cell (alpha >= 10), row by row.
    pub bits: [[u32; 4]; GRID_VEC4S],
}

/// The largest cloud map the uniform holds: 256 x 256 cells.
pub const GRID_VEC4S: usize = 512;

static CLOUD_GRID: std::sync::Mutex<Option<(u32, u32, Vec<u32>)>> = std::sync::Mutex::new(None);

/// Vanilla's cloud height, where no dimension or server sets another.
const DEFAULT_CLOUD_HEIGHT: f32 = 192.33;
static CLOUD_HEIGHT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Eternal: the dimension's `cloud_height` (servers move it, e.g. above a
/// hub built near y 192), so our clouds sit where vanilla's do.
pub fn set_cloud_height(height: f32) {
    let height = if height.is_finite() {
        height
    } else {
        DEFAULT_CLOUD_HEIGHT
    };
    CLOUD_HEIGHT.store(height.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn cloud_height() -> f32 {
    match CLOUD_HEIGHT.load(std::sync::atomic::Ordering::Relaxed) {
        0 => DEFAULT_CLOUD_HEIGHT,
        bits => f32::from_bits(bits),
    }
}

/// Eternal: the vanilla cloud renderer hands over `clouds.png`'s filled cells
/// (`filled(x, y)`) so Classic's clouds share the vanilla footprint.
pub fn set_cloud_grid(width: u32, height: u32, filled: impl Fn(u32, u32) -> bool) {
    if width == 0 || height == 0 || (width * height) as usize > GRID_VEC4S * 128 {
        *CLOUD_GRID.lock().unwrap() = None;
        return;
    }
    let mut words = vec![0u32; GRID_VEC4S * 4];
    for y in 0..height {
        for x in 0..width {
            if filled(x, y) {
                let i = (x + y * width) as usize;
                words[i >> 5] |= 1 << (i & 31);
            }
        }
    }
    *CLOUD_GRID.lock().unwrap() = Some((width, height, words));
}

impl SkyParams {
    pub fn new(settings: &NativeShaderSettings) -> Self {
        let mode = match settings.cloud_style {
            CloudStyle::Off => 0.0,
            CloudStyle::A => 1.0,
            CloudStyle::B => 2.0,
        };
        // Vivid's fluffy clouds start a little lower and are thicker.
        let height = cloud_height();
        let (base, thickness, bias) = match settings.style {
            Style::Classic => (height, 8.0, 0.0),
            Style::Vivid => (height - 16.33, 60.0, 0.13),
        };
        let mut out = Self {
            cloud: [mode, march_steps(settings.quality) as f32, base, thickness],
            sky: [bias, 1.6, 0.0, 0.0],
            grid: [0.0; 4],
            bits: [[0; 4]; GRID_VEC4S],
        };
        if let Some((w, h, words)) = CLOUD_GRID.lock().unwrap().as_ref() {
            out.grid = [*w as f32, *h as f32, 0.0, 0.0];
            for (i, v) in out.bits.iter_mut().enumerate() {
                v.copy_from_slice(&words[i * 4..i * 4 + 4]);
            }
        }
        out
    }
}

/// How many samples the volumetric march takes.
pub fn march_steps(quality: Quality) -> u32 {
    match quality {
        Quality::Low => 8,
        Quality::Medium => 12,
        Quality::High => 16,
        Quality::Ultra => 24,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cloud_style_picks_the_mode_and_quality_the_steps() {
        let mut s = NativeShaderSettings {
            cloud_style: CloudStyle::B,
            quality: Quality::Ultra,
            ..Default::default()
        };
        let p = SkyParams::new(&s);
        assert_eq!(p.cloud[0], 2.0);
        assert_eq!(p.cloud[1], 24.0);
        s.cloud_style = CloudStyle::Off;
        assert_eq!(SkyParams::new(&s).cloud[0], 0.0);
    }

    #[test]
    fn clouds_follow_the_dimension_height() {
        let s = NativeShaderSettings::default();
        set_cloud_height(320.0);
        let classic = SkyParams::new(&NativeShaderSettings {
            style: Style::Classic,
            ..s.clone()
        });
        assert_eq!(classic.cloud[2], 320.0);
        set_cloud_height(DEFAULT_CLOUD_HEIGHT);
    }

    #[test]
    fn steps_grow_with_quality() {
        assert!(march_steps(Quality::Low) < march_steps(Quality::Medium));
        assert!(march_steps(Quality::High) < march_steps(Quality::Ultra));
    }

    #[test]
    fn the_uniform_is_three_vec4s_and_the_cloud_map() {
        assert_eq!(size_of::<SkyParams>(), 48 + GRID_VEC4S * 16);
    }
}
