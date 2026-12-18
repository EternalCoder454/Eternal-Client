//! Eternal: settings profiles. A profile is the handful of settings that
//! differ between ways of playing (field of view, render distance, mouse
//! speed, framerate, the effects that get in the way in a fight), saved
//! under a name and put back in one click from Settings' Profiles tab.
//! Performance, Balanced, Quality, PvP and Building start from presets until
//! they're first saved; the player adds, renames and removes profiles of
//! their own. `settings_profiles/index.json` lists them in order with the
//! one last loaded or saved; each profile's settings are a file beside it.

use std::path::{Path, PathBuf};

use eternal_render::renderer::camera::CloudMode;
use serde::{Deserialize, Serialize};

use super::*;

/// The built-in profiles, each with a preset, in order.
pub const BUILT_IN: [&str; 5] = ["Performance", "Balanced", "Quality", "PvP", "Building"];
/// The longest a profile's name may be.
pub const MAX_NAME: usize = 20;

/// One listed profile: its name, its file's stem, and the preset it starts
/// from before it is first saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    file: String,
    #[serde(default)]
    preset: Option<String>,
}

/// The profiles in order, and the one last loaded or saved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Index {
    pub profiles: Vec<Entry>,
    /// The active profile's file.
    #[serde(default)]
    active: Option<String>,
}

impl Index {
    /// The active profile's name.
    pub fn active(&self) -> Option<&str> {
        let file = self.active.as_deref()?;
        self.profiles
            .iter()
            .find(|e| e.file == file)
            .map(|e| e.name.as_str())
    }

    fn entry(&self, name: &str) -> Option<&Entry> {
        self.profiles.iter().find(|e| e.name == name)
    }

    fn taken(&self, name: &str) -> bool {
        self.profiles
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case(name))
    }
}

/// What a profile holds, by the names `options.json` uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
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

fn path(settings_dir: &Path, file: &str) -> PathBuf {
    dir(settings_dir).join(format!("{file}.json"))
}

fn index_path(settings_dir: &Path) -> PathBuf {
    dir(settings_dir).join("index.json")
}

/// The index as first written: the built-ins, then a Custom profile saved
/// before profiles had names of their own.
fn default_index(settings_dir: &Path) -> Index {
    let mut profiles: Vec<Entry> = BUILT_IN
        .iter()
        .map(|name| Entry {
            name: (*name).to_owned(),
            file: name.to_lowercase(),
            preset: Some((*name).to_owned()),
        })
        .collect();
    if path(settings_dir, "custom").exists() {
        profiles.push(Entry {
            name: "Custom".to_owned(),
            file: "custom".to_owned(),
            preset: None,
        });
    }
    Index {
        profiles,
        active: None,
    }
}

/// Eternal: the built-in list plus every other profile file in the folder,
/// by its file name, for an index that can't be read.
fn found_index(settings_dir: &Path) -> Index {
    let mut index = default_index(settings_dir);
    let mut files: Vec<String> = std::fs::read_dir(dir(settings_dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            (path.extension()? == "json").then_some(())?;
            Some(path.file_stem()?.to_string_lossy().into_owned())
        })
        .filter(|stem| stem != "index" && !index.profiles.iter().any(|e| &e.file == stem))
        .collect();
    files.sort();
    for file in files {
        let mut name: String = file.chars().take(MAX_NAME).collect();
        while index.taken(&name) {
            name.push('_');
        }
        index.profiles.push(Entry {
            name,
            file,
            preset: None,
        });
    }
    index
}

static INDEX: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Index>>> =
    std::sync::LazyLock::new(Default::default);

/// A file stem from a name: lower-case letters and digits, `_` for the rest.
fn file_stem(name: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if stem.trim_matches('_').is_empty() {
        "profile".to_owned()
    } else {
        stem
    }
}

/// Eternal: a saved profile file as last read or written: whether it exists,
/// and what it holds. The Profiles tab describes each profile every frame;
/// it read and parsed every file each time.
#[derive(Clone)]
struct Saved {
    exists: bool,
    /// Eternal: the file's settings by name, put over the profile's base
    /// in [`overlay`], so a setting added in a later version (missing
    /// from older files) doesn't make the whole profile unreadable.
    fields: Option<serde_json::Map<String, serde_json::Value>>,
}

#[cfg(test)]
mod damage_tests {
    use super::*;

    #[test]
    fn a_profile_missing_a_setting_keeps_the_rest() {
        let base = Profile {
            fov: 70,
            render_distance: 12,
            sensitivity: 0.5,
            brightness: 0.5,
            view_bobbing: true,
            fov_effect_scale: 1.0,
            damage_tilt_strength: 1.0,
            particles: 0,
            max_framerate: 260,
            cloud_mode: 2,
            smooth_lighting: true,
            fast_leaves: false,
            biome_blend: 2,
            entity_distance: 1.0,
            vignette: true,
        };
        let fields = serde_json::json!({"fov": 95, "particles": "lots", "unknown": 1});
        let profile = overlay(base.clone(), fields.as_object().unwrap());
        assert_eq!(profile.fov, 95);
        assert_eq!(profile.particles, 0);
        assert_eq!(profile.render_distance, 12);
    }

    #[test]
    fn a_damaged_index_finds_the_players_profiles() {
        let root = std::env::temp_dir().join(format!("profiles-{}", std::process::id()));
        std::fs::create_dir_all(dir(&root)).unwrap();
        std::fs::write(path(&root, "mine"), "{}").unwrap();
        let index = found_index(&root);
        assert!(
            index
                .profiles
                .iter()
                .any(|e| e.file == "mine" && e.preset.is_none())
        );
        assert_eq!(index.profiles.len(), BUILT_IN.len() + 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// Eternal: `fields` over `base`, each one this build can't read skipped.
fn overlay(base: Profile, fields: &serde_json::Map<String, serde_json::Value>) -> Profile {
    let Ok(serde_json::Value::Object(mut merged)) = serde_json::to_value(&base) else {
        return base;
    };
    for (key, value) in fields {
        let Some(previous) = merged.insert(key.clone(), value.clone()) else {
            merged.remove(key);
            continue;
        };
        if serde_json::from_value::<Profile>(serde_json::Value::Object(merged.clone())).is_err() {
            merged.insert(key.clone(), previous);
        }
    }
    serde_json::from_value(serde_json::Value::Object(merged)).unwrap_or(base)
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
                fields: text.ok().and_then(|s| match serde_json::from_str(&s) {
                    Ok(serde_json::Value::Object(fields)) => Some(fields),
                    _ => None,
                }),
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

    /// A preset to start a built-in profile from, made from the current
    /// settings: Performance trades looks for framerate, Quality the other
    /// way, Balanced sits between; PvP drops what distracts in a fight,
    /// Building keeps the world at its best.
    fn preset(&self, name: &str) -> Option<Profile> {
        let mut p = self.current_profile();
        match name {
            "Performance" => {
                p.render_distance = p.render_distance.min(8);
                p.particles = 2;
                p.max_framerate = 260;
                p.cloud_mode = CloudMode::Off.to_u8();
                p.fast_leaves = true;
                p.biome_blend = 0;
                p.entity_distance = 0.75;
            }
            "Balanced" => {
                p.render_distance = 12;
                p.particles = 1;
                p.cloud_mode = CloudMode::Fast.to_u8();
                p.smooth_lighting = true;
                p.fast_leaves = true;
                p.biome_blend = 1;
                p.entity_distance = 1.0;
            }
            "Quality" => {
                p.render_distance = p.render_distance.max(16);
                p.particles = 0;
                p.cloud_mode = CloudMode::Fancy.to_u8();
                p.smooth_lighting = true;
                p.fast_leaves = false;
                p.biome_blend = 2;
                p.entity_distance = 1.5;
            }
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

    /// The profiles, in order, read on first use.
    pub fn profile_index(&self) -> Index {
        let mut cache = INDEX.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .entry(self.settings_dir.clone())
            .or_insert_with(|| {
                let read = std::fs::read_to_string(index_path(&self.settings_dir));
                match read.as_deref().map(serde_json::from_str::<Index>) {
                    Ok(Ok(index)) => index,
                    // Eternal: the list is damaged, not gone: the player's
                    // own profiles are found from their files, so the next
                    // save doesn't write a list without them.
                    Ok(Err(_)) => found_index(&self.settings_dir),
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        found_index(&self.settings_dir)
                    }
                    Err(_) => default_index(&self.settings_dir),
                }
            })
            .clone()
    }

    fn write_index(&self, index: Index) {
        if let Ok(json) = serde_json::to_string_pretty(&index) {
            super::disk_writer::write(
                index_path(&self.settings_dir),
                json.into_bytes(),
                "the settings profiles' list",
            );
        }
        INDEX
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(self.settings_dir.clone(), index);
    }

    fn set_active(&self, name: &str) {
        let mut index = self.profile_index();
        let file = index.entry(name).map(|e| e.file.clone());
        if file.is_some() && index.active != file {
            index.active = file;
            self.write_index(index);
        }
    }

    /// The file `name` saves to, when it is listed.
    fn profile_path(&self, name: &str) -> Option<PathBuf> {
        let index = self.profile_index();
        Some(path(&self.settings_dir, &index.entry(name)?.file))
    }

    /// Whether `name` has been saved.
    pub fn profile_saved(&self, name: &str) -> bool {
        self.profile_path(name).is_some_and(|p| saved(&p).exists)
    }

    /// The profile `name`: as saved, else its preset.
    fn profile(&self, name: &str) -> Option<Profile> {
        let index = self.profile_index();
        let entry = index.entry(name)?;
        let preset = entry.preset.as_deref().and_then(|name| self.preset(name));
        match saved(&path(&self.settings_dir, &entry.file)).fields {
            Some(fields) => Some(overlay(
                preset.unwrap_or_else(|| self.current_profile()),
                &fields,
            )),
            None => preset,
        }
    }

    /// Saves the current settings as `name`, which becomes the active one.
    pub fn save_profile(&mut self, name: &str) {
        let Some(path) = self.profile_path(name) else {
            return;
        };
        let profile = self.current_profile();
        match serde_json::to_string_pretty(&profile) {
            // Eternal: on the menus' writer thread, and known at once.
            Ok(json) => {
                super::disk_writer::write(path.clone(), json.into_bytes(), "a settings profile");
                SAVED.lock().unwrap_or_else(|e| e.into_inner()).insert(
                    path,
                    Saved {
                        exists: true,
                        fields: match serde_json::to_value(&profile) {
                            Ok(serde_json::Value::Object(fields)) => Some(fields),
                            _ => None,
                        },
                    },
                );
                self.set_active(name);
            }
            Err(error) => tracing::warn!("Failed to save the {name} profile: {error}"),
        }
    }

    /// Adds a profile holding the current settings, named `Profile N`, and
    /// returns its name.
    pub fn new_profile(&mut self) -> String {
        let mut index = self.profile_index();
        let name = (1..)
            .map(|n| format!("Profile {n}"))
            .find(|n| !index.taken(n))
            .unwrap_or_default();
        let stem = file_stem(&name);
        let file = (0..)
            .map(|n| {
                if n == 0 {
                    stem.clone()
                } else {
                    format!("{stem}_{n}")
                }
            })
            .find(|f| {
                !index.profiles.iter().any(|e| &e.file == f)
                    && !path(&self.settings_dir, f).exists()
            })
            .unwrap_or(stem);
        index.profiles.push(Entry {
            name: name.clone(),
            file,
            preset: None,
        });
        self.write_index(index);
        self.save_profile(&name);
        name
    }

    /// Renames `old` to `new` (trimmed). False when `new` is empty, too long
    /// or another profile's name.
    pub fn rename_profile(&mut self, old: &str, new: &str) -> bool {
        let new = new.trim();
        if new.is_empty() || new.chars().count() > MAX_NAME {
            return false;
        }
        let mut index = self.profile_index();
        if new != old && index.taken(new) && !new.eq_ignore_ascii_case(old) {
            return false;
        }
        let Some(entry) = index.profiles.iter_mut().find(|e| e.name == old) else {
            return false;
        };
        entry.name = new.to_owned();
        self.write_index(index);
        true
    }

    /// Removes `name` and its saved file.
    pub fn delete_profile(&mut self, name: &str) {
        let mut index = self.profile_index();
        let Some(i) = index.profiles.iter().position(|e| e.name == name) else {
            return;
        };
        let entry = index.profiles.remove(i);
        if index.active.as_deref() == Some(entry.file.as_str()) {
            index.active = None;
        }
        let file = path(&self.settings_dir, &entry.file);
        if let Err(error) = std::fs::remove_file(&file)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("Failed to remove the {name} profile: {error}");
        }
        SAVED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&file);
        self.write_index(index);
    }

    /// Puts `name`'s settings back; false when there's nothing to load.
    pub fn load_profile(&mut self, name: &str) -> bool {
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
        eternal_game::particle::set_status(self.particles);
        self.max_framerate = p.max_framerate;
        self.cloud_mode = CloudMode::from_u8(p.cloud_mode);
        self.smooth_lighting = p.smooth_lighting;
        self.fast_leaves = p.fast_leaves;
        self.biome_blend = p.biome_blend.min(7);
        self.entity_distance = p.entity_distance.clamp(0.5, 5.0);
        self.vignette = p.vignette;
        self.settings_dirty = true;
        self.set_active(name);
        true
    }

    /// What loading `name` would set, for its row's description.
    pub fn profile_summary(&self, name: &str) -> String {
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

/// What the Profiles page's rows left behind.
pub struct ProfileRows {
    pub hovered: bool,
    pub clicked: bool,
    /// The description for the panel, and the hovered row's top.
    pub tip: Option<(String, f32)>,
}

#[cfg(feature = "test-harness")]
use super::options::{LOAD_PROFILE, SAVE_PROFILE};

/// The Profiles page's colours, as Settings' rows have them.
const ROW: [f32; 4] = [0.0, 0.0, 0.0, 0x90 as f32 / 255.0];
const ROW_HOVERED: [f32; 4] = [0.0, 0.0, 0.0, 0xE0 as f32 / 255.0];
const ACCENT: [f32; 4] = common::rgb(0x55FFFF);
const DIM: [f32; 4] = [0.6, 0.6, 0.6, 1.0];

/// The Profiles page's sizes, in GUI pixels.
const PROFILE_ROW_H: f32 = 20.0;
const PROFILE_GAP: f32 = 2.0;
const PROFILE_BTN_W: f32 = 34.0;
const PROFILE_X_W: f32 = 14.0;

impl MainMenu {
    /// The Profiles page's height: a row per profile and New Profile.
    pub fn profile_rows_height(&self, gs: f32) -> f32 {
        let rows = self.profile_index().profiles.len() + 1;
        rows as f32 * (PROFILE_ROW_H + PROFILE_GAP) * gs
    }

    /// Ends a rename: kept when `commit` and the name is free, else undone.
    pub fn end_profile_rename(&mut self, commit: bool) {
        let Some(old) = self.renaming_profile.take() else {
            return;
        };
        if commit {
            let new = self.profile_name.value().to_owned();
            self.rename_profile(&old, &new);
        }
        self.profile_name.set_focused(false);
        if self.focused_field == Some(1) {
            self.focused_field = None;
        }
    }

    fn start_profile_rename(&mut self, name: &str, gs: f32, text_width_fn: common::TextWidthFn) {
        self.end_profile_rename(true);
        self.unfocus_current_field();
        let fs = common::FONT_SIZE * gs;
        let wf = |s: &str| text_width_fn(s, fs);
        self.profile_name.set_value(name, 200.0 * gs, &wf);
        self.profile_name.set_focused(true);
        self.focused_field = Some(1);
        self.renaming_profile = Some(name.to_owned());
    }

    /// Draws the profiles from `[x, y, w]`, each a name with compact Load,
    /// Save and remove buttons, the active one highlighted, and New Profile
    /// last. A click on a name renames it in place.
    #[allow(clippy::too_many_arguments)]
    pub fn push_profile_rows(
        &mut self,
        elements: &mut Vec<MenuElement>,
        [x, mut y, w]: [f32; 3],
        (top, bottom): (f32, f32),
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        gs: f32,
    ) -> ProfileRows {
        let px = |v: f32| v * gs;
        let fs = common::FONT_SIZE * gs;
        let text_w = |s: &str| text_width_fn(s, fs);
        let row_h = px(PROFILE_ROW_H);
        let text_y = |y: f32, h: f32| y + (h - fs) / 2.0 + px(1.0);
        let in_view = input.cursor.1 >= top && input.cursor.1 < bottom;
        let index = self.profile_index();
        let active = index.active().map(str::to_owned);
        let mut out = ProfileRows {
            hovered: false,
            clicked: false,
            tip: None,
        };
        enum Act {
            Load(String),
            Save(String),
            Delete(String),
            Rename(String),
            New,
        }
        let mut act = None;
        let renaming = self.renaming_profile.clone();
        for entry in &index.profiles {
            let name = entry.name.as_str();
            let is_active = active.as_deref() == Some(name);
            let row = [x, y, w, row_h];
            let row_hit = in_view && common::hit_test(input.cursor, row);
            out.hovered |= row_hit;
            elements.push(MenuElement::Rect {
                x,
                y,
                w,
                h: row_h,
                corner_radius: 0.0,
                color: if row_hit || is_active {
                    ROW_HOVERED
                } else {
                    ROW
                },
            });
            if is_active {
                elements.push(MenuElement::Rect {
                    x,
                    y,
                    w: px(2.0),
                    h: row_h,
                    corner_radius: 0.0,
                    color: ACCENT,
                });
            }
            // The buttons, right to left: remove, Save, Load.
            let bh = row_h - px(6.0);
            let by = y + px(3.0);
            let x_btn = [x + w - px(3.0 + PROFILE_X_W), by, px(PROFILE_X_W), bh];
            let save_btn = [
                x_btn[0] - px(2.0 + PROFILE_BTN_W),
                by,
                px(PROFILE_BTN_W),
                bh,
            ];
            let load_btn = [
                save_btn[0] - px(2.0 + PROFILE_BTN_W),
                by,
                px(PROFILE_BTN_W),
                bh,
            ];
            let name_area = [x + px(6.0), y, load_btn[0] - x - px(10.0), row_h];
            #[cfg(feature = "test-harness")]
            {
                crate::ui::harness_buttons::note(&format!("{LOAD_PROFILE} {name}"), load_btn);
                crate::ui::harness_buttons::note(&format!("{SAVE_PROFILE} {name}"), save_btn);
                crate::ui::harness_buttons::note(&format!("Remove Profile: {name}"), x_btn);
                crate::ui::harness_buttons::note(&format!("Rename Profile: {name}"), name_area);
            }
            for (area, label, tip) in [
                (
                    load_btn,
                    "Load",
                    format!("Load {name}. {}", self.profile_summary(name)),
                ),
                (
                    save_btn,
                    "Save",
                    format!(
                        "Save your current view, mouse and framerate settings as {name}{}.",
                        if self.profile_saved(name) {
                            ", replacing what it held"
                        } else {
                            ""
                        }
                    ),
                ),
                (x_btn, "x", format!("Remove {name}.")),
            ] {
                let hit = in_view && common::hit_test(input.cursor, area);
                elements.push(MenuElement::Rect {
                    x: area[0],
                    y: area[1],
                    w: area[2],
                    h: area[3],
                    corner_radius: 0.0,
                    color: if hit {
                        [1.0, 1.0, 1.0, 0.25]
                    } else {
                        [1.0, 1.0, 1.0, 0.08]
                    },
                });
                elements.push(MenuElement::Text {
                    x: area[0] + (area[2] - text_w(label)) / 2.0,
                    y: text_y(area[1], area[3]),
                    text: label.into(),
                    scale: fs,
                    color: if hit { WHITE } else { DIM },
                    centered: false,
                });
                if hit {
                    out.tip = Some((tip, y));
                    if input.clicked {
                        act = Some(match label {
                            "Load" => Act::Load(name.to_owned()),
                            "Save" => Act::Save(name.to_owned()),
                            _ => Act::Delete(name.to_owned()),
                        });
                    }
                }
            }
            if renaming.as_deref() == Some(name) {
                let fh = px(14.0);
                self.text_field(
                    elements,
                    TextTarget::ProfileName,
                    1,
                    input,
                    name_area[0] - px(2.0),
                    y + (row_h - fh) / 2.0,
                    name_area[2],
                    fh,
                    fs,
                    gs,
                    text_width_fn,
                );
                if input.enter {
                    act = Some(Act::Rename(String::new()));
                }
            } else {
                let hit = in_view && common::hit_test(input.cursor, name_area);
                elements.push(MenuElement::Text {
                    x: name_area[0],
                    y: text_y(y, row_h),
                    text: name.into(),
                    scale: fs,
                    color: if is_active {
                        ACCENT
                    } else if hit {
                        WHITE
                    } else {
                        [0.85, 0.85, 0.85, 1.0]
                    },
                    centered: false,
                });
                if is_active {
                    let tag = "Active";
                    elements.push(MenuElement::Text {
                        x: name_area[0] + text_w(name) + px(6.0),
                        y: text_y(y, row_h),
                        text: tag.into(),
                        scale: fs,
                        color: DIM,
                        centered: false,
                    });
                }
                if hit {
                    out.tip = Some((
                        format!("{name}. {} Click to rename.", self.profile_summary(name)),
                        y,
                    ));
                    if input.clicked {
                        act = Some(Act::Rename(name.to_owned()));
                    }
                }
            }
            y += row_h + px(PROFILE_GAP);
        }
        // New Profile.
        let new_area = [x, y, w, row_h];
        #[cfg(feature = "test-harness")]
        crate::ui::harness_buttons::note("New Profile", new_area);
        let hit = in_view && common::hit_test(input.cursor, new_area);
        out.hovered |= hit;
        elements.push(MenuElement::Rect {
            x,
            y,
            w,
            h: row_h,
            corner_radius: 0.0,
            color: if hit { ROW_HOVERED } else { ROW },
        });
        elements.push(MenuElement::Text {
            x: x + px(6.0),
            y: text_y(y, row_h),
            text: "+ New Profile".into(),
            scale: fs,
            color: if hit { WHITE } else { DIM },
            centered: false,
        });
        if hit {
            out.tip = Some((
                "Adds a profile holding your current settings. Name it right away.".to_owned(),
                y,
            ));
            if input.clicked {
                act = Some(Act::New);
            }
        }
        // A click anywhere else ends a rename, keeping the new name.
        if input.clicked
            && renaming.is_some()
            && !matches!(act, Some(Act::Rename(ref n)) if n.is_empty())
        {
            let editing = self.focused_field == Some(1);
            let on_field = editing && out.hovered && act.is_none();
            if !on_field {
                self.end_profile_rename(true);
            }
        }
        out.clicked = act.is_some();
        match act {
            Some(Act::Load(name)) => {
                self.load_profile(&name);
            }
            Some(Act::Save(name)) => self.save_profile(&name),
            Some(Act::Delete(name)) => {
                if self.renaming_profile.as_deref() == Some(name.as_str()) {
                    self.end_profile_rename(false);
                }
                self.delete_profile(&name);
            }
            Some(Act::Rename(name)) if name.is_empty() => self.end_profile_rename(true),
            Some(Act::Rename(name)) => self.start_profile_rename(&name, gs, text_width_fn),
            Some(Act::New) => {
                let name = self.new_profile();
                self.start_profile_rename(&name, gs, text_width_fn);
            }
            None => {}
        }
        out
    }
}
