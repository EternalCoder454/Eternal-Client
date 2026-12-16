//! Vanilla `FogRenderer.computeFogColor` and the fog environments
//! (`FogRenderer.FOG_ENVIRONMENTS`): the colour the world fogs to, the sky
//! disc fades into at its rim, and the screen clears to, and how close the
//! fog comes in lava, powder snow, blindness and darkness. Colours are
//! vanilla's sRGB values.

use glam::{FloatExt, Vec3};

use super::pipelines::sky::SkyState;

/// The fog colour for a camera looking along `forward`, `render_distance`
/// chunks out.
pub fn fog_color(sky: &SkyState, forward: Vec3, render_distance: u32) -> Vec3 {
    base_color(sky, forward, render_distance) * (1.0 - sky.void_darkness).powi(2)
}

/// `AtmosphericFogEnvironment.getBaseColor`: the fog colour, tinted toward the
/// sunrise when looking at the sun's side, then pulled toward the sky colour
/// at short render distances.
fn base_color(sky: &SkyState, forward: Vec3, render_distance: u32) -> Vec3 {
    let attributes = &sky.attributes;
    let mut fog = attributes.fog_color;
    if render_distance >= 4 {
        let sun_x = if attributes.sun_angle.to_radians().sin() > 0.0 {
            -1.0
        } else {
            1.0
        };
        let toward_sun = forward.x * sun_x;
        let sunrise = attributes.sunrise_sunset_color;
        if toward_sun > 0.0 && sunrise.w > 0.0 {
            fog = fog.lerp(sunrise.truncate(), toward_sun * sunrise.w);
        }
    }
    let sky_color = weather_darken(attributes.sky_color, sky.rain(), sky.thunder());
    let sky_fog_end = (attributes.sky_fog_end_distance / 16.0).min(render_distance as f32);
    let mix = 1.0
        - 0.25
            .lerp(1.0, (sky_fog_end / 32.0).clamp(0.0, 1.0))
            .powf(0.25);
    fog.lerp(sky_color, mix)
}

/// What the camera is inside that replaces the atmosphere's fog (vanilla
/// `FogType`; water keeps its own flag).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraFluid {
    #[default]
    None,
    Lava,
    PowderSnow,
}

/// What pulls the fog in or tints it besides the atmosphere.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FogEffects {
    pub fluid: CameraFluid,
    pub spectator: bool,
    pub fire_resistant: bool,
    /// Blindness: `min(1, duration / 20)`, 1 while infinite, 0 without.
    pub blindness: f32,
    /// The darkness effect's blend factor (`MobEffectInstance.BlendState`).
    pub darkness: f32,
    /// `GameRenderer.getNightVisionScale`, 0 without night vision.
    pub night_vision: f32,
    /// `GameRenderer.getBossOverlayWorldDarkening`.
    pub boss_darken: f32,
    /// A boss bar asks for world fog
    /// (`BossHealthOverlay.shouldCreateWorldFog`).
    pub boss_fog: bool,
    /// `LocalPlayer.getWaterVision`, which scales the water fog's end (at
    /// least a quarter); `None` is full vision.
    pub water_vision: Option<f32>,
}

/// `LocalPlayer.getWaterVision`: nothing for the first 5 seconds under
/// water, 0.6 by then, and full at 30.
pub fn water_vision(ticks: i32) -> f32 {
    if ticks >= 600 {
        return 1.0;
    }
    let first = (ticks as f32 / 100.0).clamp(0.0, 1.0);
    let rest = if ticks < 100 {
        0.0
    } else {
        ((ticks - 100) as f32 / 500.0).clamp(0.0, 1.0)
    };
    first * 0.6 + rest * 0.39999998
}

/// `LavaFogEnvironment.getBaseColor`.
pub const LAVA_FOG_COLOR: Vec3 = Vec3::new(0x99 as f32 / 255.0, 0x19 as f32 / 255.0, 0.0);
/// `PowderSnowFogEnvironment.getBaseColor`.
pub const POWDER_SNOW_FOG_COLOR: Vec3 = Vec3::new(
    0x9F as f32 / 255.0,
    0xBB as f32 / 255.0,
    0xCC as f32 / 255.0,
);

/// The frame's fog colour: the environment's base colour (lava, powder
/// snow, water or the atmosphere), darkened by the void, blindness and
/// darkness except in lava and powder snow, dimmed by a boss's world
/// darkening and brightened by night vision.
pub fn frame_fog_color(
    sky: &SkyState,
    forward: Vec3,
    render_distance: u32,
    eyes_in_water: bool,
) -> Vec3 {
    let fx = &sky.fog_effects;
    let (mut color, darkens) = match fx.fluid {
        CameraFluid::Lava => (LAVA_FOG_COLOR, false),
        CameraFluid::PowderSnow => (POWDER_SNOW_FOG_COLOR, false),
        CameraFluid::None if eyes_in_water => (Vec3::from(super::camera::WATER_FOG_COLOR), true),
        CameraFluid::None => (base_color(sky, forward, render_distance), true),
    };
    if darkens {
        // The fog environments' `getModifiedDarkness`: blindness ending
        // fades its black out over its last second, darkness by its blend.
        let mut light = 1.0 - sky.void_darkness;
        if fx.blindness > 0.0 {
            light = light.min(1.0 - fx.blindness);
        }
        if fx.darkness > 0.0 {
            light = light.min(1.0 - fx.darkness);
        }
        color *= light * light;
    }
    if fx.boss_darken > 0.0 {
        color *= 1.0 - 0.3 * fx.boss_darken;
    }
    if fx.night_vision > 0.0 && fx.blindness == 0.0 && fx.darkness == 0.0 {
        let brightest = color.max_element();
        if brightest > 0.0 {
            color = color.lerp(color / brightest, fx.night_vision);
        }
    }
    color
}

/// The fog band of the environment that comes before water and the
/// atmosphere: environmental start, end and the sky's end, in blocks.
/// Lava, then powder snow, then blindness, then darkness, as vanilla's
/// `FOG_ENVIRONMENTS` order them.
pub fn effect_fog(fx: &FogEffects, render_blocks: f32) -> Option<(f32, f32, f32)> {
    let spectator = (-8.0, render_blocks * 0.5);
    let band = |(start, end): (f32, f32)| Some((start, end, end));
    match fx.fluid {
        CameraFluid::Lava if fx.spectator => return band(spectator),
        CameraFluid::Lava if fx.fire_resistant => return band((0.0, 5.0)),
        CameraFluid::Lava => return band((0.25, 1.0)),
        CameraFluid::PowderSnow if fx.spectator => return band(spectator),
        CameraFluid::PowderSnow => return band((0.0, 2.0)),
        CameraFluid::None => {}
    }
    if fx.blindness > 0.0 {
        let f = render_blocks.lerp(5.0, fx.blindness);
        return Some((f * 0.25, f, f * 0.8));
    }
    if fx.darkness > 0.0 {
        let f = render_blocks.lerp(15.0, fx.darkness);
        return Some((f * 0.75, f, f));
    }
    None
}

/// `AtmosphericFogEnvironment.setupFog` while a boss bar asks for world
/// fog: environmental start and end.
pub fn boss_fog(render_blocks: f32) -> (f32, f32) {
    (render_blocks * 0.05, render_blocks.min(192.0) * 0.5)
}

/// `AtmosphericFogEnvironment.applyWeatherDarken`.
fn weather_darken(mut color: Vec3, rain: f32, thunder: f32) -> Vec3 {
    if rain > 0.0 {
        let scale = Vec3::new(1.0 - rain * 0.5, 1.0 - rain * 0.5, 1.0 - rain * 0.4);
        color = (color * scale).clamp(Vec3::ZERO, Vec3::ONE);
    }
    if thunder > 0.0 {
        color = (color * (1.0 - thunder * 0.5)).clamp(Vec3::ZERO, Vec3::ONE);
    }
    color
}

/// `FogRenderer`'s void darkness: 0 above the world's floor plus the onset
/// range, rising to 1 at the floor. A superflat level's range is 1 block.
pub fn void_darkness(eye_y: f64, min_y: i32, flat: bool) -> f32 {
    let onset = if flat { 1.0 } else { 32.0 };
    ((onset + min_y as f32 - eye_y as f32) / onset).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use eternal_game::world::environment::rgb_hex;

    use super::*;

    fn noon() -> SkyState {
        let mut sky = SkyState::default_day();
        sky.attributes.fog_color = rgb_hex(0xC0D8FF);
        sky.attributes.sky_color = rgb_hex(0x78A7FF);
        sky
    }

    #[test]
    fn short_render_distances_pull_the_fog_toward_the_sky() {
        let sky = noon();
        let fog = |rd| fog_color(&sky, Vec3::Z, rd);
        assert_eq!(fog(32), rgb_hex(0xC0D8FF));
        let pull = |rd: f32| 1.0 - 0.25.lerp(1.0, rd / 32.0).powf(0.25);
        let expected = |rd| rgb_hex(0xC0D8FF).lerp(rgb_hex(0x78A7FF), pull(rd));
        assert!((fog(12) - expected(12.0)).abs().max_element() < 1e-6);
        assert!((fog(4) - expected(4.0)).abs().max_element() < 1e-6);
    }

    #[test]
    fn the_fog_takes_the_sunrise_when_facing_the_sun() {
        let mut sky = noon();
        // Past noon the sun is on the -X side.
        sky.attributes.sun_angle = 80.0;
        sky.attributes.sunrise_sunset_color = rgb_hex(0xFFDA63).extend(0.5);
        let toward = fog_color(&sky, Vec3::NEG_X, 32);
        let away = fog_color(&sky, Vec3::X, 32);
        assert_eq!(away, rgb_hex(0xC0D8FF));
        assert_eq!(toward, rgb_hex(0xC0D8FF).lerp(rgb_hex(0xFFDA63), 0.5));
    }

    #[test]
    fn lava_and_powder_snow_fog_close_in_and_take_their_colours() {
        let mut sky = noon();
        sky.fog_effects.fluid = CameraFluid::Lava;
        assert_eq!(frame_fog_color(&sky, Vec3::Z, 12, false), LAVA_FOG_COLOR);
        assert_eq!(effect_fog(&sky.fog_effects, 192.0), Some((0.25, 1.0, 1.0)));
        sky.fog_effects.fire_resistant = true;
        assert_eq!(effect_fog(&sky.fog_effects, 192.0), Some((0.0, 5.0, 5.0)));
        sky.fog_effects.fluid = CameraFluid::PowderSnow;
        assert_eq!(
            frame_fog_color(&sky, Vec3::Z, 12, false),
            POWDER_SNOW_FOG_COLOR
        );
        assert_eq!(effect_fog(&sky.fog_effects, 192.0), Some((0.0, 2.0, 2.0)));
    }

    #[test]
    fn blindness_blacks_out_and_pulls_the_fog_to_five_blocks() {
        let mut sky = noon();
        sky.fog_effects.blindness = 1.0;
        assert_eq!(frame_fog_color(&sky, Vec3::Z, 12, false), Vec3::ZERO);
        assert_eq!(effect_fog(&sky.fog_effects, 192.0), Some((1.25, 5.0, 4.0)));
        // Its last second fades back toward the render distance.
        sky.fog_effects.blindness = 0.5;
        let (_, end, _) = effect_fog(&sky.fog_effects, 192.0).unwrap();
        assert_eq!(end, 98.5);
    }

    #[test]
    fn water_vision_ramps_over_thirty_seconds() {
        assert_eq!(water_vision(0), 0.0);
        assert!((water_vision(100) - 0.6).abs() < 1e-6);
        assert!((water_vision(350) - 0.8).abs() < 1e-6);
        assert_eq!(water_vision(600), 1.0);
    }

    #[test]
    fn night_vision_lifts_the_brightest_channel_to_full() {
        let mut sky = noon();
        sky.fog_effects.night_vision = 1.0;
        let fog = frame_fog_color(&sky, Vec3::Z, 32, false);
        assert!((fog.max_element() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_void_darkens_below_the_floor() {
        assert_eq!(void_darkness(100.0, -64, false), 0.0);
        assert_eq!(void_darkness(-48.0, -64, false), 0.5);
        assert_eq!(void_darkness(-60.0, -64, true), 0.0);
        assert_eq!(void_darkness(-64.0, -64, true), 1.0);
    }
}
