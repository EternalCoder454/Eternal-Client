//! Eternal: the native shader's frame uniform, set 0 binding 1 beside the
//! camera uniform at binding 0. std140; `native_common.glsl` mirrors it
//! field for field, so the two change together.

use glam::{DVec3, Mat4, Vec3, Vec4};

use super::settings::{NativeShaderSettings, Style};

/// Everything the passes read about the frame that the camera uniform
/// doesn't carry. Matrices are column-major, in the eye-relative space
/// `CameraUniform::view_proj` takes.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct NativeFrame {
    pub inv_view_proj: [f32; 16],
    pub shadow_view_proj: [f32; 16],
    /// xyz: towards the sun; w: its height (the sine of its elevation).
    pub sun_dir: [f32; 4],
    /// xyz: towards the moon; w: its height.
    pub moon_dir: [f32; 4],
    /// xyz: towards the light that casts the shadows (the sun by day, the
    /// moon by night); w: 1 when shadows are drawn.
    pub light_dir: [f32; 4],
    /// rgb: that light's colour with its strength; w: daylight, 0 to 1.
    pub light_color: [f32; 4],
    /// rgb: the sky's colour overhead (linear); w: 1 under the Vivid style.
    pub sky_zenith: [f32; 4],
    /// rgb: the sky's colour at the horizon (linear); w: the moon's phase,
    /// 0 full, 4 new (vanilla's numbering).
    pub sky_horizon: [f32; 4],
    /// rgb: ambient light from the sky; w: the least any surface gets.
    pub ambient: [f32; 4],
    /// rgb: the block light's colour; w: 1 when ore veins glow.
    pub block_tint: [f32; 4],
    /// x: seconds; y: rain; z: thunder; w: how wet the ground is.
    pub time: [f32; 4],
    /// x: dimension (0 overworld, 1 nether, 2 end); y: the cold-biome
    /// factor; z: 1 when the eye is under water; w: the frame index.
    pub world: [f32; 4],
    /// x: style (0 Classic, 1 Vivid); y: exposure; z: saturation; w: 1 when
    /// foliage waves.
    pub style: [f32; 4],
    /// xy: the render size in pixels; zw: its reciprocal.
    pub screen: [f32; 4],
    /// x: one shadow texel's width in blocks; y: the map's side in texels;
    /// z: filter taps; w: the shadow distance in blocks.
    pub shadow: [f32; 4],
}

/// What [`NativeFrame::new`] reads.
pub struct FrameInputs<'a> {
    pub inv_view_proj: Mat4,
    pub shadow_view_proj: Mat4,
    /// The absolute eye position and the render anchor (`Camera::anchor`).
    pub eye: DVec3,
    pub anchor: DVec3,
    /// Degrees, as the sky's attributes give them.
    pub sun_angle: f32,
    pub moon_angle: f32,
    pub rain: f32,
    pub thunder: f32,
    /// Vanilla's sky colour and fog colour, sRGB.
    pub sky_color: Vec3,
    pub fog_color: Vec3,
    pub sunset: Vec4,
    pub dimension: f32,
    /// Vanilla's moon phase, 0 (full) to 7.
    pub moon_phase: u8,
    pub eyes_in_water: bool,
    pub seconds: f32,
    pub frame: u32,
    pub extent: (u32, u32),
    pub settings: &'a NativeShaderSettings,
}

/// Where the sun or moon sits at celestial `degrees` (the pose the sky draws
/// them with: up at 0, setting towards -X).
pub fn celestial_direction(degrees: f32) -> Vec3 {
    let a = degrees.to_radians();
    // Eternal: the path leans towards the south, so noon light is not
    // straight down: walls catch sun and shadows have a length.
    let tilt = SKY_TILT_DEGREES.to_radians();
    Vec3::new(-a.sin(), a.cos() * tilt.cos(), a.cos() * tilt.sin())
}

/// How far the sun and moon's path leans from straight overhead.
pub const SKY_TILT_DEGREES: f32 = 24.0;

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn linear(c: Vec3) -> Vec3 {
    c.max(Vec3::ZERO).powf(2.2)
}

/// The direction towards the light that casts shadows this frame: the sun
/// by day, the moon by night; `None` with Shadows off or while that light is
/// at or under the horizon (nothing to cast, so the pass is skipped).
pub fn shadow_light(
    settings: &NativeShaderSettings,
    sun_angle: f32,
    moon_angle: f32,
) -> Option<Vec3> {
    let sun = celestial_direction(sun_angle);
    let light = if sun.y > -0.05 {
        sun
    } else {
        celestial_direction(moon_angle)
    };
    (settings.shadows && light.y > 0.02).then_some(light)
}

impl NativeFrame {
    pub fn new(i: &FrameInputs) -> Self {
        let sun = celestial_direction(i.sun_angle);
        let moon = celestial_direction(i.moon_angle);
        let sun_up = sun.y > -0.05;
        let light = if sun_up { sun } else { moon };
        // Eternal: the Nether and the End have no sun or moon to light or
        // shadow anything; a dim ambient and block light carry the scene.
        let overworld = i.dimension < 0.5;
        let shadows = overworld && shadow_light(i.settings, i.sun_angle, i.moon_angle).is_some();

        let day = smoothstep(-0.10, 0.20, sun.y);
        let sun_strength = smoothstep(-0.07, 0.05, sun.y);
        // Low sun is warm; high sun nearly white with a hint of cream.
        let warm = 1.0 - smoothstep(0.05, 0.50, sun.y);
        let sun_color = Vec3::new(1.0, 0.94, 0.84).lerp(Vec3::new(1.0, 0.54, 0.20), warm)
            * (1.85 + 0.40 * warm)
            * sun_strength;
        // The moon lights less the less of it is lit: a new moon is dark.
        let phase_angle = f32::from(i.moon_phase % 8) * std::f32::consts::FRAC_PI_4;
        let moon_lit = 0.5 + 0.5 * phase_angle.cos();
        let moon_color = Vec3::new(0.55, 0.68, 1.0)
            * 0.07
            * (0.3 + 0.7 * moon_lit)
            * smoothstep(-0.05, 0.15, moon.y);
        let storm = 1.0 - 0.75 * i.rain - 0.1 * i.thunder;
        let light_color = if sun_up { sun_color } else { moon_color } * storm.max(0.1);
        let (light_color, day) = if overworld {
            (light_color, day)
        } else {
            (Vec3::ZERO, 0.0)
        };

        let zenith = linear(i.sky_color);
        let horizon = linear(i.fog_color);
        // The sky colour the environment hands over is the daytime one at
        // every hour, so the night ambient is its own cool blue-black.
        let day_ambient = (zenith * 0.85 + horizon * 0.15) * 0.95;
        let night_ambient = Vec3::new(0.020, 0.030, 0.066);
        let ambient = night_ambient.lerp(day_ambient, day) + Vec3::splat(0.004);
        // Eternal: ambient and floor light per dimension. The Nether's is a
        // warm dull glow (it has no sky light, so the floor is what shows);
        // the End's a dim purple.
        let (ambient, floor) = match i.dimension.round() as u32 {
            0 => (ambient, 0.006),
            1 => (Vec3::new(0.05, 0.03, 0.025), 0.195),
            _ => (Vec3::new(0.110, 0.055, 0.340), 0.200),
        };
        let vivid = i.settings.style == Style::Vivid;
        let (w, h) = (i.extent.0.max(1) as f32, i.extent.1.max(1) as f32);
        let distance = i.settings.quality.shadow_distance();
        let side = i.settings.quality.shadow_resolution() as f32;
        // Sunset glow lifts the horizon.
        let sky_horizon = horizon + linear(i.sunset.truncate()) * i.sunset.w * 0.5;

        Self {
            inv_view_proj: i.inv_view_proj.to_cols_array(),
            shadow_view_proj: i.shadow_view_proj.to_cols_array(),
            sun_dir: sun.extend(sun.y).to_array(),
            moon_dir: moon.extend(moon.y).to_array(),
            light_dir: light.extend(f32::from(u8::from(shadows))).to_array(),
            light_color: light_color.extend(day).to_array(),
            sky_zenith: zenith.extend(f32::from(u8::from(vivid))).to_array(),
            sky_horizon: sky_horizon.extend(f32::from(i.moon_phase % 8)).to_array(),
            ambient: ambient.extend(floor).to_array(),
            block_tint: Vec3::new(1.0, 0.60, 0.28)
                .extend(f32::from(u8::from(i.settings.glowing_ores)))
                .to_array(),
            time: [i.seconds, i.rain, i.thunder, 0.0],
            world: [
                i.dimension,
                0.0,
                f32::from(u8::from(i.eyes_in_water)),
                i.frame as f32,
            ],
            style: [
                f32::from(u8::from(vivid)),
                1.0,
                if vivid { 0.92 } else { 0.86 },
                f32::from(u8::from(i.settings.waving_foliage)),
            ],
            screen: [w, h, 1.0 / w, 1.0 / h],
            shadow: [
                2.0 * distance / side,
                side,
                i.settings.quality.shadow_taps() as f32,
                distance,
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(settings: &NativeShaderSettings, sun: f32, moon: f32) -> FrameInputs<'_> {
        FrameInputs {
            inv_view_proj: Mat4::IDENTITY,
            shadow_view_proj: Mat4::IDENTITY,
            eye: DVec3::ZERO,
            anchor: DVec3::ZERO,
            sun_angle: sun,
            moon_angle: moon,
            rain: 0.0,
            thunder: 0.0,
            sky_color: Vec3::new(0.47, 0.65, 1.0),
            fog_color: Vec3::new(0.75, 0.85, 1.0),
            sunset: Vec4::ZERO,
            dimension: 0.0,
            moon_phase: 0,
            eyes_in_water: false,
            seconds: 0.0,
            frame: 0,
            extent: (1280, 720),
            settings,
        }
    }

    #[test]
    fn noon_sun_is_overhead_and_midnight_moon_takes_over() {
        let s = NativeShaderSettings::default();
        let noon = NativeFrame::new(&inputs(&s, 0.0, 180.0));
        assert!((noon.light_dir[1] - SKY_TILT_DEGREES.to_radians().cos()).abs() < 1e-5);
        assert!(noon.light_color[3] > 0.99);
        let midnight = NativeFrame::new(&inputs(&s, 180.0, 0.0));
        // The moon is overhead at midnight, and lights more dimly.
        assert!(midnight.light_dir[1] > 0.9);
        assert!(midnight.light_color[0] < noon.light_color[0] * 0.3);
    }

    #[test]
    fn sunset_is_warmer_than_noon() {
        let s = NativeShaderSettings::default();
        let noon = NativeFrame::new(&inputs(&s, 0.0, 180.0));
        let sunset = NativeFrame::new(&inputs(&s, 82.0, 262.0));
        let ratio = |f: &NativeFrame| f.light_color[2] / f.light_color[0];
        assert!(ratio(&sunset) < ratio(&noon));
    }

    #[test]
    fn the_nether_and_the_end_have_no_sun_and_a_new_moon_is_dark() {
        let s = NativeShaderSettings::default();
        let mut i = inputs(&s, 0.0, 180.0);
        i.dimension = 1.0;
        let nether = NativeFrame::new(&i);
        assert_eq!(nether.light_color, [0.0; 4]);
        assert_eq!(nether.light_dir[3], 0.0);
        let mut i = inputs(&s, 180.0, 0.0);
        i.moon_phase = 0;
        let full = NativeFrame::new(&i);
        i.moon_phase = 4;
        let new = NativeFrame::new(&i);
        assert_eq!(new.sky_horizon[3], 4.0);
        assert!(new.light_color[2] < full.light_color[2] * 0.5);
    }

    #[test]
    fn the_uniform_is_a_multiple_of_sixteen_bytes() {
        assert_eq!(size_of::<NativeFrame>() % 16, 0);
        assert_eq!(size_of::<NativeFrame>(), 2 * 64 + 13 * 16);
    }
}
