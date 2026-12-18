// SPDX-License-Identifier: GPL-3.0-or-later
//! Eternal: Zoom, Eternal Client's take on the Ok Zoomer mod, built in.
//!
//! Hold the Zoom key (C) to zoom in 4x. While zoomed, scroll to zoom further
//! or back, and middle-click to return to 4x. The zoom eases in and out over
//! a few ticks, mouse look slows with it, and the crosshair hides. The
//! settings are on Settings' Zoom tab, which keeps them in `config/zoom.json`
//! in the game folder and hands a change to the game at once. The key binds
//! are in Controls > Key Binds under Zoom. (It was a built-in plugin until
//! 2026-12-15; it runs in the game itself now.)
//!
//! The scroll and transition rules follow Ok Zoomer's: scroll step `s` zooms
//! by `scroll_base ^ (s / scroll_resolution)`, and a transition eases the
//! field of view multiplier from where it is toward `1 / zoom` over
//! `transition_ticks` ticks, interpolated between ticks. The defaults follow
//! the Zume mod's: 4x (step 4 at base 2 and resolution 2, each scroll about
//! the 1.4x a Zume notch moves there) eased out over 150 ms (3 ticks) on a
//! quartic, the cinematic camera while zoomed, and mouse look slowed no
//! further than 40%, on Zume's curve (see [`ZoomState::view`]).

use std::path::{Path, PathBuf};

use eternal_plugin_api::ViewTweaks;
use eternal_render::renderer::pipelines::menu_overlay::MenuElement;
use serde::{Deserialize, Serialize};

use crate::input::{Action, InputQuery};

/// How the Zoom key works.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoomMode {
    /// Zoomed while held.
    #[default]
    Hold,
    /// Each press zooms in or back out.
    Toggle,
    /// Always zoomed; hold the key to scroll the zoom.
    Persistent,
}

/// The curve a zoom follows from start to end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transition {
    Instant,
    Linear,
    /// Eases in and out, gently.
    Smooth,
    Sine,
    /// Cubic, eases in and out more firmly.
    Balanced,
    /// Overshoots a little and settles.
    Spring,
    /// Fast, then settling: Zume's quartic ease-out
    /// (`EasingUtil.in` at exponent 4).
    #[default]
    EaseOut,
}

impl Transition {
    pub const ALL: [Self; 7] = [
        Self::Instant,
        Self::Linear,
        Self::Smooth,
        Self::Sine,
        Self::Balanced,
        Self::Spring,
        Self::EaseOut,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Instant => "Instant",
            Self::Linear => "Linear",
            Self::Smooth => "Smooth",
            Self::Sine => "Sine",
            Self::Balanced => "Balanced",
            Self::Spring => "Spring",
            Self::EaseOut => "Ease Out",
        }
    }

    /// Progress along the curve at `x` (0 to 1) of the way through.
    pub fn apply(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Instant => 1.0,
            Self::Linear => x,
            Self::Smooth => x * x * x * (x * (x * 6.0 - 15.0) + 10.0),
            Self::Sine => -((std::f32::consts::PI * x).cos() - 1.0) / 2.0,
            Self::Balanced => {
                if x < 0.5 {
                    4.0 * x * x * x
                } else {
                    1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
                }
            }
            Self::Spring => {
                const C1: f32 = 1.70158;
                const C3: f32 = C1 + 1.0;
                1.0 + C3 * (x - 1.0).powi(3) + C1 * (x - 1.0).powi(2)
            }
            Self::EaseOut => 1.0 - (1.0 - x).powi(4),
        }
    }
}

impl ZoomMode {
    pub const ALL: [Self; 3] = [Self::Hold, Self::Toggle, Self::Persistent];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hold => "Hold",
            Self::Toggle => "Toggle",
            Self::Persistent => "Persistent",
        }
    }
}

/// What draws over the view while zoomed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overlay {
    #[default]
    Off,
    /// Darkens the edges of the screen.
    Vignette,
}

impl Overlay {
    pub const ALL: [Self; 2] = [Self::Off, Self::Vignette];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Vignette => "Vignette",
        }
    }
}

/// The file the settings live in, in the game's `config` folder.
pub const SETTINGS_FILE: &str = "zoom.json";

/// `config/zoom.json`. Zume's defaults (see [`Settings::default`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Which defaults the file was written under: missing (0) in a file
    /// from before Zume's, which [`Settings::load`] replaces with them,
    /// changed or not (the user's call, 2026-12-13).
    #[serde(default)]
    pub defaults_version: u32,
    pub zoom_mode: ZoomMode,
    pub start_transition: Transition,
    pub end_transition: Transition,
    pub start_transition_ticks: u32,
    pub end_transition_ticks: u32,
    /// Slows mouse look as far as the view is zoomed.
    pub reduce_sensitivity: bool,
    /// Multiplies that slowed look speed.
    pub sensitivity_scale: f32,
    /// Zume's `mouseSensitivityFloor`: the least mouse look slows to, as a
    /// share of normal, at the farthest zoom.
    pub sensitivity_floor: f32,
    /// Vanilla's smooth camera while zoomed.
    pub cinematic_camera: bool,
    pub cinematic_camera_speed: f32,
    pub hide_crosshair: bool,
    /// Shrinks view bobbing with the zoom.
    pub reduce_view_bobbing: bool,
    /// Zooms the held items with the world.
    pub zoom_hands: bool,
    pub zoom_overlay: Overlay,
    /// The mouse wheel zooms further or back while zoomed.
    pub zoom_scrolling: bool,
    /// Middle-click returns to the default zoom while zoomed.
    pub reset_zoom_with_mouse: bool,
    /// Each zoom starts at the default step, not where the last one ended.
    pub forget_scroll_step: bool,
    pub scroll_transition: Transition,
    pub scroll_transition_ticks: u32,
    pub scroll_base: f32,
    pub scroll_resolution: u32,
    pub default_scroll_step: u32,
    pub scroll_step_limit: u32,
}

/// The defaults' version a file written now carries.
const DEFAULTS_VERSION: u32 = 1;

impl Default for Settings {
    /// Zume's defaults (`ZumeConfig`): hold to zoom 4x, eased out over
    /// `zoomSmoothnessMs` 150 at `animationEasingExponent` 4, cinematic
    /// zoom on, look slowed to `mouseSensitivityFloor` 0.4 at the most, and
    /// scrolling that starts each zoom over. Zume leaves the crosshair and
    /// view bobbing alone.
    fn default() -> Self {
        Self {
            defaults_version: DEFAULTS_VERSION,
            zoom_mode: ZoomMode::Hold,
            start_transition: Transition::EaseOut,
            end_transition: Transition::EaseOut,
            start_transition_ticks: 3,
            end_transition_ticks: 3,
            reduce_sensitivity: true,
            sensitivity_scale: 1.0,
            sensitivity_floor: 0.4,
            cinematic_camera: true,
            cinematic_camera_speed: 1.0,
            hide_crosshair: false,
            reduce_view_bobbing: false,
            zoom_hands: true,
            zoom_overlay: Overlay::Off,
            zoom_scrolling: true,
            reset_zoom_with_mouse: true,
            forget_scroll_step: true,
            scroll_transition: Transition::EaseOut,
            // A scroll takes half: Zume's 150 ms.
            scroll_transition_ticks: 6,
            scroll_base: 2.0,
            scroll_resolution: 2,
            default_scroll_step: 4,
            // 64x, about Zume's `minFOV` 1 from a 70 field of view.
            scroll_step_limit: 12,
        }
    }
}

#[cfg(test)]
impl Settings {
    /// The defaults before Zume's, after Ok Zoomer's, as a file written
    /// then holds them.
    fn ok_zoomer() -> Self {
        Self {
            defaults_version: 0,
            start_transition: Transition::Smooth,
            end_transition: Transition::Smooth,
            start_transition_ticks: 8,
            end_transition_ticks: 8,
            cinematic_camera: false,
            hide_crosshair: true,
            reduce_view_bobbing: true,
            scroll_transition: Transition::Smooth,
            scroll_transition_ticks: 8,
            scroll_resolution: 5,
            default_scroll_step: 10,
            scroll_step_limit: 35,
            ..Self::default()
        }
    }
}

impl Settings {
    /// Reads `path`, or writes the defaults there when it is missing.
    pub fn load(path: &Path) -> Self {
        match std::fs::read(path) {
            Ok(bytes) => {
                let settings: Self =
                    serde_json::from_slice(&bytes).unwrap_or_else(|_| Self::default());
                if settings.defaults_version < DEFAULTS_VERSION {
                    let settings = Self::default();
                    let _ = settings.save(path);
                    return settings;
                }
                settings
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let settings = Self::default();
                let _ = settings.save(path);
                settings
            }
            // Eternal: unreadable isn't missing: the defaults, without
            // writing them over the player's file.
            Err(_) => Self::default(),
        }
    }

    /// Eternal: through a temporary file, so a crash can't cut it short.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        let mut temp = path.as_os_str().to_owned();
        temp.push(".tmp");
        let temp = std::path::PathBuf::from(temp);
        std::fs::write(&temp, json)?;
        std::fs::rename(&temp, path)
    }

    /// The zoom at scroll step `step`.
    pub fn divisor(&self, step: u32) -> f32 {
        if step == 0 {
            return 1.0;
        }
        let base = self.scroll_base.max(1.0);
        base.powf(step as f32 / self.scroll_resolution.max(1) as f32)
    }
}

/// The zoom's state: whether it is on, how far, and the transition toward
/// that, advanced each tick.
#[derive(Debug)]
pub struct ZoomState {
    pub settings: Settings,
    pub active: bool,
    pub step: u32,
    /// The field of view multiplier this tick and last, which frames
    /// interpolate between.
    multiplier: f32,
    last_multiplier: f32,
    /// How dark the overlay is (0 to 1), this tick and last.
    fade: f32,
    last_fade: f32,
    /// Where the transition started, its length, and ticks into it.
    from_multiplier: f32,
    from_fade: f32,
    ticks: u32,
    target_ticks: u32,
    curve: Transition,
}

impl ZoomState {
    pub fn new(settings: Settings) -> Self {
        let step = settings.default_scroll_step.min(settings.scroll_step_limit);
        Self {
            settings,
            active: false,
            step,
            multiplier: 1.0,
            last_multiplier: 1.0,
            fade: 0.0,
            last_fade: 0.0,
            from_multiplier: 1.0,
            from_fade: 0.0,
            ticks: 0,
            target_ticks: 0,
            curve: Transition::Instant,
        }
    }

    fn target(&self) -> (f32, f32) {
        if self.active {
            (1.0 / self.settings.divisor(self.step), 1.0)
        } else {
            (1.0, 0.0)
        }
    }

    /// Starts a transition from where the view is now toward the target.
    fn retarget(&mut self, curve: Transition, ticks: u32) {
        self.from_multiplier = self.multiplier;
        self.from_fade = self.fade;
        self.curve = curve;
        self.target_ticks = ticks;
        self.ticks = 0;
        if ticks == 0 {
            (self.multiplier, self.fade) = self.target();
        }
    }

    /// Zooms in or back out.
    pub fn set_active(&mut self, active: bool) {
        if active == self.active {
            return;
        }
        self.active = active;
        if !active && self.settings.forget_scroll_step {
            self.step = self
                .settings
                .default_scroll_step
                .min(self.settings.scroll_step_limit);
        }
        let s = &self.settings;
        let (curve, ticks) = if active {
            (s.start_transition, s.start_transition_ticks)
        } else {
            (s.end_transition, s.end_transition_ticks)
        };
        self.retarget(curve, ticks);
    }

    /// Zooms one scroll step further (`up`) or back, within the limits.
    pub fn scroll(&mut self, up: bool) {
        let step = if up {
            (self.step + 1).min(self.settings.scroll_step_limit)
        } else {
            self.step.saturating_sub(1)
        };
        self.set_step(step);
    }

    /// Returns to the default zoom.
    pub fn reset(&mut self) {
        self.set_step(
            self.settings
                .default_scroll_step
                .min(self.settings.scroll_step_limit),
        );
    }

    fn set_step(&mut self, step: u32) {
        if step == self.step {
            return;
        }
        self.step = step;
        if self.active {
            // As Ok Zoomer: a scroll mid-zoom takes half a transition.
            let (curve, ticks) = (
                self.settings.scroll_transition,
                self.settings.scroll_transition_ticks / 2,
            );
            self.retarget(curve, ticks);
        }
    }

    /// One game tick along the transition.
    pub fn tick(&mut self) {
        self.last_multiplier = self.multiplier;
        self.last_fade = self.fade;
        let (to_multiplier, to_fade) = self.target();
        if self.ticks >= self.target_ticks {
            (self.multiplier, self.fade) = (to_multiplier, to_fade);
            return;
        }
        self.ticks += 1;
        let progress = self
            .curve
            .apply(self.ticks as f32 / self.target_ticks as f32)
            .min(1.2);
        self.multiplier = lerp(progress, self.from_multiplier, to_multiplier);
        self.fade = lerp(progress, self.from_fade, to_fade).clamp(0.0, 1.0);
    }

    /// The field of view multiplier at `partial_tick` between ticks.
    pub fn fov_scale(&self, partial_tick: f32) -> f32 {
        lerp(partial_tick, self.last_multiplier, self.multiplier)
    }

    fn overlay_fade(&self, partial_tick: f32) -> f32 {
        lerp(partial_tick, self.last_fade, self.fade)
    }

    /// The view at `partial_tick`, as the game should draw it.
    pub fn view(&self, partial_tick: f32) -> ViewTweaks {
        let s = &self.settings;
        let fov = self.fov_scale(partial_tick);
        let zoomed = fov < 0.999;
        ViewTweaks {
            fov_scale: fov,
            hand_fov_scale: if s.zoom_hands { fov } else { 1.0 },
            // Zume's `transformMouseSensitivity`: from the floor at full
            // zoom to normal unzoomed, along its zoom level, which is the
            // square root of the field of view multiplier at its
            // `zoomEasingExponent` 2.
            look_scale: if s.reduce_sensitivity && zoomed {
                let floor = s.sensitivity_floor.clamp(0.0, 1.0);
                (floor + (1.0 - floor) * fov.sqrt()) * s.sensitivity_scale
            } else {
                1.0
            },
            smooth_camera: if s.cinematic_camera && self.active {
                s.cinematic_camera_speed.max(0.01)
            } else {
                0.0
            },
            bob_scale: if s.reduce_view_bobbing { fov } else { 1.0 },
            hide_crosshair: s.hide_crosshair && self.active,
            ..ViewTweaks::default()
        }
    }
}

fn lerp(t: f32, from: f32, to: f32) -> f32 {
    from + (to - from) * t
}

/// Zoom in a world: the zoom state plus the keys' last positions, to see
/// presses, and the view it asked for this frame.
pub struct Zoom {
    state: ZoomState,
    zoom_held: bool,
    in_held: bool,
    out_held: bool,
    reset_held: bool,
    partial_tick: f32,
    view: ViewTweaks,
}

impl Zoom {
    /// Zoom with the settings in `config/zoom.json` under `game_dir`.
    pub fn load(game_dir: &Path) -> Self {
        Self::new(Settings::load(&settings_path(game_dir)))
    }

    pub fn new(settings: Settings) -> Self {
        Self {
            state: ZoomState::new(settings),
            zoom_held: false,
            in_held: false,
            out_held: false,
            reset_held: false,
            partial_tick: 0.0,
            view: ViewTweaks::default(),
        }
    }

    /// Takes changed settings, keeping a zoom in progress.
    pub fn set_settings(&mut self, settings: Settings) {
        if settings != self.state.settings {
            self.state.step = self.state.step.min(settings.scroll_step_limit);
            self.state.settings = settings;
        }
    }

    /// Leaving a world: unzoomed, the keys forgotten.
    pub fn leave(&mut self) {
        let settings = self.state.settings.clone();
        *self = Self::new(settings);
    }

    pub fn tick(&mut self) {
        self.state.tick();
    }

    /// Reads the keys (`None` while a screen has the input, so they read as
    /// up) and works out this frame's view.
    pub fn frame(&mut self, input: Option<&dyn InputQuery>, partial_tick: f32) {
        self.partial_tick = partial_tick;
        let down = |action: Action| input.is_some_and(|i| i.action_held(action));
        let just = |action: Action| input.is_some_and(|i| i.action_input_just_pressed(action));
        let held = down(Action::Zoom);
        let pressed = just(Action::Zoom) || held && !self.zoom_held;
        self.zoom_held = held;
        match self.state.settings.zoom_mode {
            ZoomMode::Hold => self.state.set_active(held),
            ZoomMode::Toggle => {
                if pressed {
                    let active = !self.state.active;
                    self.state.set_active(active);
                }
            }
            ZoomMode::Persistent => self.state.set_active(true),
        }
        let edge = |action: Action, last: &mut bool| {
            let now = down(action);
            let pressed = just(action) || now && !*last;
            *last = now;
            pressed
        };
        let (zoom_in, zoom_out, reset) = (
            edge(Action::ZoomIn, &mut self.in_held),
            edge(Action::ZoomOut, &mut self.out_held),
            edge(Action::ZoomReset, &mut self.reset_held),
        );
        if self.state.active {
            if zoom_in {
                self.state.scroll(true);
            }
            if zoom_out {
                self.state.scroll(false);
            }
            if reset {
                self.state.reset();
            }
        }
        self.view = self.state.view(partial_tick);
    }

    /// The view asked for at the last frame.
    pub fn view(&self) -> ViewTweaks {
        self.view
    }

    /// The mouse wheel in a world: true if zoom took it.
    pub fn scroll(&mut self, delta: f64) -> bool {
        let s = &self.state.settings;
        let scrollable = s.zoom_scrolling
            && self.state.active
            && (s.zoom_mode != ZoomMode::Persistent || self.zoom_held);
        if !scrollable || delta == 0.0 {
            return false;
        }
        // A wheel line is a step, as one notch is.
        for _ in 0..(delta.abs().round() as u32).clamp(1, 100) {
            self.state.scroll(delta > 0.0);
        }
        true
    }

    /// A middle click in a world: true if it reset the zoom (and so does
    /// nothing else).
    pub fn middle_click(&mut self) -> bool {
        if self.state.settings.reset_zoom_with_mouse && self.state.active {
            self.state.reset();
            return true;
        }
        false
    }

    /// The vignette overlay, over the HUD; `sw`/`sh` in window pixels.
    pub fn hud(&self, elements: &mut Vec<MenuElement>, sw: f32, sh: f32) {
        if self.state.settings.zoom_overlay != Overlay::Vignette {
            return;
        }
        let fade = self.state.overlay_fade(self.partial_tick);
        if fade <= 0.0 {
            return;
        }
        // Bands from the edge in, darkest outside: a soft vignette.
        const BANDS: u32 = 16;
        let depth = sw.min(sh) * 0.3;
        let band = depth / BANDS as f32;
        let mut rect = |x: f32, y: f32, w: f32, h: f32, alpha: f32| {
            elements.push(MenuElement::Rect {
                x,
                y,
                w,
                h,
                corner_radius: 0.0,
                color: [0.0, 0.0, 0.0, alpha],
            });
        };
        for i in 0..BANDS {
            let inset = i as f32 * band;
            let alpha = (1.0 - i as f32 / BANDS as f32).powi(2) * 0.55 * fade;
            rect(inset, inset, sw - 2.0 * inset, band, alpha);
            rect(inset, sh - inset - band, sw - 2.0 * inset, band, alpha);
            rect(inset, inset + band, band, sh - 2.0 * (inset + band), alpha);
            rect(
                sw - inset - band,
                inset + band,
                band,
                sh - 2.0 * (inset + band),
                alpha,
            );
        }
    }
}

/// `config/zoom.json` in the game folder.
pub fn settings_path(game_dir: &Path) -> PathBuf {
    game_dir.join("config").join(SETTINGS_FILE)
}

/// Two sets of view changes together, as the plugin host folds its
/// plugins'.
pub fn combine(a: ViewTweaks, b: ViewTweaks) -> ViewTweaks {
    ViewTweaks {
        fov_scale: a.fov_scale * b.fov_scale,
        hand_fov_scale: a.hand_fov_scale * b.hand_fov_scale,
        look_scale: a.look_scale * b.look_scale,
        smooth_camera: a.smooth_camera.max(b.smooth_camera),
        bob_scale: a.bob_scale * b.bob_scale,
        hide_crosshair: a.hide_crosshair || b.hide_crosshair,
        ..a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_step_is_4x_and_scrolling_doubles_every_two_steps() {
        let s = Settings::default();
        assert_eq!(s.divisor(s.default_scroll_step), 4.0);
        assert_eq!(s.divisor(6), 8.0);
        assert_eq!(s.divisor(s.scroll_step_limit), 64.0);
        assert_eq!(s.divisor(0), 1.0);
    }

    #[test]
    fn a_file_from_before_zumes_defaults_moves_to_them() {
        let dir = std::env::temp_dir().join(format!("eternal-zoom-{}", std::process::id()));
        let path = dir.join(SETTINGS_FILE);
        let mut old = serde_json::to_value(Settings::ok_zoomer()).unwrap();
        let fields = old.as_object_mut().unwrap();
        fields.remove("defaults_version");
        fields.remove("sensitivity_floor");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, old.to_string()).unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        assert_eq!(Settings::load(&path), Settings::default(), "saved over");

        // Changed by hand before, too.
        let customized = Settings {
            defaults_version: 0,
            zoom_mode: ZoomMode::Toggle,
            ..Settings::ok_zoomer()
        };
        customized.save(&path).unwrap();
        assert_eq!(Settings::load(&path), Settings::default());

        // A change made since stays.
        let since = Settings {
            zoom_mode: ZoomMode::Toggle,
            ..Settings::default()
        };
        since.save(&path).unwrap();
        assert_eq!(Settings::load(&path), since);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_curve_runs_from_start_to_end() {
        for curve in [
            Transition::Linear,
            Transition::Smooth,
            Transition::Sine,
            Transition::Balanced,
            Transition::Spring,
            Transition::EaseOut,
        ] {
            assert!(curve.apply(0.0).abs() < 1e-6, "{curve:?}");
            assert!((curve.apply(1.0) - 1.0).abs() < 1e-6, "{curve:?}");
        }
        assert!(Transition::Spring.apply(0.8) > 1.0, "the spring overshoots");
    }

    #[test]
    fn zooming_eases_to_a_quarter_over_three_ticks_and_back() {
        let mut zoom = ZoomState::new(Settings::default());
        zoom.set_active(true);
        let mut last = 1.0;
        for _ in 0..3 {
            zoom.tick();
            assert!(zoom.fov_scale(1.0) <= last);
            last = zoom.fov_scale(1.0);
        }
        assert_eq!(zoom.fov_scale(1.0), 0.25);
        let view = zoom.view(1.0);
        // Zume's curve: 0.4 + 0.6 * sqrt(0.25).
        assert!((view.look_scale - 0.7).abs() < 1e-6);
        assert!(view.smooth_camera > 0.0, "Zume's cinematic zoom");
        assert!(!view.hide_crosshair);

        zoom.set_active(false);
        for _ in 0..3 {
            zoom.tick();
        }
        assert_eq!(zoom.fov_scale(1.0), 1.0);
        assert_eq!(zoom.view(1.0), ViewTweaks::default());
    }

    #[test]
    fn scrolling_zooms_within_the_limits_and_is_forgotten_after() {
        let mut zoom = ZoomState::new(Settings::default());
        zoom.set_active(true);
        for _ in 0..100 {
            zoom.scroll(true);
        }
        assert_eq!(zoom.step, 12);
        for _ in 0..100 {
            zoom.scroll(false);
        }
        assert_eq!(zoom.step, 0);
        zoom.set_active(false);
        assert_eq!(zoom.step, 4);
    }

    #[test]
    fn frames_interpolate_between_ticks() {
        let settings = Settings {
            start_transition: Transition::Linear,
            ..Settings::default()
        };
        let mut zoom = ZoomState::new(settings);
        zoom.set_active(true);
        zoom.tick();
        let (before, after) = (zoom.fov_scale(0.0), zoom.fov_scale(1.0));
        let middle = zoom.fov_scale(0.5);
        assert!(after < middle && middle < before);
    }

    #[test]
    fn settings_files_fill_missing_fields_with_defaults() {
        let s: Settings = serde_json::from_str(r#"{"zoom_mode":"toggle"}"#).unwrap();
        assert_eq!(s.zoom_mode, ZoomMode::Toggle);
        assert_eq!(s.scroll_base, 2.0);
    }
}
