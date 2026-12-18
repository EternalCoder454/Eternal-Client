//! Eternal: voice chat settings, kept in `config/voice.json`.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    PushToTalk,
    Voice,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::PushToTalk => "Push to Talk",
            Self::Voice => "Voice Activation",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::PushToTalk => Self::Voice,
            Self::Voice => Self::PushToTalk,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub mode: Mode,
    /// Voice activation opens above this level, in dBFS.
    pub threshold_db: f32,
    pub mic_volume: f32,
    pub output_volume: f32,
    /// Empty: the system default.
    pub input_device: String,
    pub output_device: String,
    pub muted: bool,
    pub deafened: bool,
    pub show_hud_icon: bool,
    pub show_head_icons: bool,
    /// Per-player volume, by UUID.
    pub player_volumes: HashMap<String, f32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: Mode::PushToTalk,
            threshold_db: -50.0,
            mic_volume: 1.0,
            output_volume: 1.0,
            input_device: String::new(),
            output_device: String::new(),
            muted: false,
            deafened: false,
            show_hud_icon: true,
            show_head_icons: true,
            player_volumes: HashMap::new(),
        }
    }
}

/// Eternal: the game folder this launch uses (`--gameDir`, a profile, a
/// test's own folder); the default profile only when none was set.
static PROFILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Names the launch's game folder; call before voice settings are read.
pub fn set_profile_dir(dir: PathBuf) {
    let _ = PROFILE.set(dir);
}

impl Settings {
    pub fn path() -> PathBuf {
        PROFILE
            .get()
            .cloned()
            .unwrap_or_else(|| pomme_dirs::layout().default_profile())
            .join("config")
            .join("voice.json")
    }

    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .map(|bytes| Self::parse(&bytes))
            .unwrap_or_default()
    }

    /// Eternal: setting by setting over the defaults, so one this build
    /// can't read (a mode from a newer build) loses only itself, not the
    /// per-player volumes and mutes.
    fn parse(bytes: &[u8]) -> Self {
        if let Ok(settings) = serde_json::from_slice(bytes) {
            return settings;
        }
        let Ok(serde_json::Value::Object(fields)) = serde_json::from_slice(bytes) else {
            return Self::default();
        };
        let mut merged = serde_json::to_value(Self::default()).unwrap_or_default();
        if let serde_json::Value::Object(defaults) = &mut merged {
            for (key, value) in fields {
                let previous = defaults.insert(key.clone(), value);
                if serde_json::from_value::<Self>(serde_json::Value::Object(defaults.clone()))
                    .is_err()
                {
                    tracing::warn!("voice.json: ignoring {key} this version can't read");
                    match previous {
                        Some(previous) => defaults.insert(key, previous),
                        None => defaults.remove(&key),
                    };
                }
            }
        }
        serde_json::from_value(merged).unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = eternal_core::util::write_atomic(&path, &json);
        }
    }

    pub fn volume_of(&self, player: &uuid::Uuid) -> f32 {
        self.player_volumes
            .get(&player.to_string())
            .copied()
            .unwrap_or(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_survive_a_partial_file() {
        let s: Settings = serde_json::from_str(r#"{"mode":"voice","threshold_db":-40.0}"#).unwrap();
        assert_eq!(s.mode, Mode::Voice);
        assert_eq!(s.threshold_db, -40.0);
        assert!(s.enabled && s.show_hud_icon);
        assert_eq!(Mode::PushToTalk.next(), Mode::Voice);
        assert_eq!(s.volume_of(&uuid::Uuid::nil()), 1.0);
    }

    #[test]
    fn one_unreadable_setting_keeps_the_rest() {
        let nil = uuid::Uuid::nil().to_string();
        let json =
            format!(r#"{{"mode":"whisper","player_volumes":{{"{nil}":0.25}},"muted":true}}"#);
        let s = Settings::parse(json.as_bytes());
        assert_eq!(s.mode, Settings::default().mode);
        assert!(s.muted);
        assert_eq!(s.volume_of(&uuid::Uuid::nil()), 0.25);
    }
}
