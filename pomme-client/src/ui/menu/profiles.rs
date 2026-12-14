//! Eternal: settings profiles. A profile is the handful of settings that
//! differ between ways of playing (field of view, render distance, mouse
//! speed, framerate, the effects that get in the way in a fight), saved
//! under a name and put back in one click from Video Settings' Profiles
//! tab. PvP and Building start from presets until they're first saved;
//! Custom starts empty. Everything else stays as it is.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::*;
use crate::renderer::camera::CloudMode;

/// The profiles offered, in order.
pub(super) const PROFILES: [&str; 3] = ["PvP", "Building", "Custom"];

/// What a profile holds, by the names `options.json` uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Profile {
    fov: u32,
    render_distance: u32,
    sensitivity: f32,
    brightness: f32,
    view_bobbing: bool,
    fov_effect_scale: f32,
    damage_tilt_strength: f32,
    particles: u8,
    max_framerate: u32,
    cloud_mode: u8,
    smooth_lighting: bool,
    fast_leaves: bool,
    biome_blend: u8,
    entity_distance: f32,
    vignette: bool,
}

fn dir(settings_dir: &Path) -> PathBuf {
    settings_dir.join("settings_profiles")
}

fn path(settings_dir: &Path, name: &str) -> PathBuf {
    dir(settings_dir).join(format!("{}.json", name.to_lowercase()))
}

/// Eternal: a saved profile file as last read or written: whether it exists,
/// and what it holds. The Profiles tab describes each profile every frame;
/// it read and parsed all three files each time.
#[derive(Clone)]
struct Saved {
    exists: bool,
    profile: Option<Profile>,
}

static SAVED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Saved>>> =
    std::sync::LazyLock::new(Default::default);

/// The profile file at `path`, read on first use.
fn saved(path: &Path) -> Saved {
    let mut cache = SAVED.lock().unwrap_or_else(|e| e.into_inner());
    cache
        .entry(path.to_path_buf())
        .or_insert_with(|| {
            let text = std::fs::read_to_string(path);
            Saved {
                exists: text.is_ok() || path.exists(),
                profile: text.ok().and_then(|s| serde_json::from_str(&s).ok()),
            }
        })
        .clone()
}

impl MainMenu {
    fn current_profile(&self) -> Profile {
        Profile {
            fov: self.fov,
            render_distance: self.render_distance,
            sensitivity: self.sensitivity,
            brightness: self.brightness,
            view_bobbing: self.view_bobbing,
            fov_effect_scale: self.fov_effect_scale,
            damage_tilt_strength: self.damage_tilt_strength,
            particles: self.particles,
            max_framerate: self.max_framerate,
            cloud_mode: self.cloud_mode.to_u8(),
            smooth_lighting: self.smooth_lighting,
            fast_leaves: self.fast_leaves,
            biome_blend: self.biome_blend,
            entity_distance: self.entity_distance,
            vignette: self.vignette,
        }
    }

    /// A preset to start PvP and Building from, made from the current
    /// settings: PvP drops what distracts in a fight and favours framerate,
    /// Building keeps the world at its best.
    fn preset(&self, name: &str) -> Option<Profile> {
        let mut p = self.current_profile();
        match name {
            "PvP" => {
                p.view_bobbing = false;
                p.fov_effect_scale = 0.0;
                p.damage_tilt_strength = 0.0;
                p.particles = 2;
                p.cloud_mode = CloudMode::Off.to_u8();
                p.fast_leaves = true;
                p.biome_blend = 0;
                p.vignette = false;
            }
            "Building" => {
                p.view_bobbing = true;
                p.fov_effect_scale = 1.0;
                p.damage_tilt_strength = 1.0;
                p.particles = 0;
                p.cloud_mode = CloudMode::Fancy.to_u8();
                p.smooth_lighting = true;
                p.fast_leaves = false;
                p.biome_blend = 2;
                p.vignette = true;
            }
            _ => return None,
        }
        Some(p)
    }

    /// Whether `name` has been saved.
    pub(super) fn profile_saved(&self, name: &str) -> bool {
        saved(&path(&self.settings_dir, name)).exists
    }

    /// The profile `name`: as saved, else its preset.
    fn profile(&self, name: &str) -> Option<Profile> {
        saved(&path(&self.settings_dir, name))
            .profile
            .or_else(|| self.preset(name))
    }

    /// Saves the current settings as `name`.
    pub(super) fn save_profile(&mut self, name: &str) {
        let profile = self.current_profile();
        let path = path(&self.settings_dir, name);
        match serde_json::to_string_pretty(&profile) {
            // Eternal: on the menus' writer thread, and known at once.
            Ok(json) => {
                super::disk_writer::write(path.clone(), json.into_bytes(), "a settings profile");
                SAVED.lock().unwrap_or_else(|e| e.into_inner()).insert(
                    path,
                    Saved {
                        exists: true,
                        profile: Some(profile),
                    },
                );
            }
            Err(error) => tracing::warn!("Failed to save the {name} profile: {error}"),
        }
    }

    /// Puts `name`'s settings back; false when there's nothing to load.
    pub(super) fn load_profile(&mut self, name: &str) -> bool {
        let Some(p) = self.profile(name) else {
            return false;
        };
        self.fov = p.fov;
        self.render_distance = p.render_distance;
        self.sensitivity = p.sensitivity;
        self.brightness = p.brightness;
        self.view_bobbing = p.view_bobbing;
        self.fov_effect_scale = p.fov_effect_scale;
        self.damage_tilt_strength = p.damage_tilt_strength;
        self.particles = p.particles.min(2);
        crate::particle::set_status(self.particles);
        self.max_framerate = p.max_framerate;
        self.cloud_mode = CloudMode::from_u8(p.cloud_mode);
        self.smooth_lighting = p.smooth_lighting;
        self.fast_leaves = p.fast_leaves;
        self.biome_blend = p.biome_blend.min(7);
        self.entity_distance = p.entity_distance.clamp(0.5, 5.0);
        self.vignette = p.vignette;
        self.settings_dirty = true;
        true
    }

    /// What loading `name` would set, for its row's description.
    pub(super) fn profile_summary(&self, name: &str) -> String {
        let Some(p) = self.profile(name) else {
            return "Nothing saved yet. Save one first.".to_owned();
        };
        let on = |b: bool| if b { "on" } else { "off" };
        format!(
            "{}FOV {}, render distance {}, max FPS {}, view bobbing {}, particles {}, \
             clouds {}, leaves {}.",
            if self.profile_saved(name) {
                ""
            } else {
                "Not saved yet; this is its preset. "
            },
            p.fov,
            p.render_distance,
            if p.max_framerate >= 260 {
                "unlimited".to_owned()
            } else {
                p.max_framerate.to_string()
            },
            on(p.view_bobbing),
            ["all", "decreased", "minimal"][usize::from(p.particles.min(2))],
            CloudMode::from_u8(p.cloud_mode).label().to_lowercase(),
            if p.fast_leaves { "fast" } else { "fancy" },
        )
    }
}
