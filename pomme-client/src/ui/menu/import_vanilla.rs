//! Eternal: on the first launch, with no `options.json` yet, the settings
//! vanilla's `options.txt` holds come across: one in the game directory,
//! else the vanilla launcher's own. Only what both games have is taken,
//! converted to how this client keeps it; the rest stays at its default.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::Settings;

/// The vanilla launcher's `options.txt`.
fn vanilla_options() -> Option<PathBuf> {
    // Test runs keep to their own directory.
    if cfg!(feature = "test-harness") {
        return None;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = if cfg!(target_os = "windows") {
        PathBuf::from(std::env::var_os("APPDATA")?).join(".minecraft")
    } else if cfg!(target_os = "macos") {
        home?.join("Library/Application Support/minecraft")
    } else {
        home?.join(".minecraft")
    };
    Some(path.join("options.txt"))
}

/// The settings `options.txt` gives, with no `options.json` to keep.
pub(super) fn import(game_dir: &Path) -> Option<Settings> {
    if game_dir.join("options.json").exists() {
        return None;
    }
    let (path, text) = [Some(game_dir.join("options.txt")), vanilla_options()]
        .into_iter()
        .flatten()
        .find_map(|path| Some((path.clone(), std::fs::read_to_string(path).ok()?)))?;
    let settings = convert(&text)?;
    tracing::info!("Imported settings from {}", path.display());
    Some(settings)
}

/// `options.txt`'s lines over the default settings.
fn convert(text: &str) -> Option<Settings> {
    let mut out = serde_json::to_value(Settings::default()).ok()?;
    let map = out.as_object_mut()?;
    let mut keys: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        let num = value.parse::<f64>().ok();
        let flag = match value {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        };
        let mut set = |name: &str, v: Option<Value>| {
            if let Some(v) = v
                && map.contains_key(name)
            {
                map.insert(name.to_owned(), v);
            }
        };
        match key {
            // Vanilla keeps the field of view as -1..1 about 70 degrees.
            "fov" => set("fov", num.map(|f| json!((70.0 + f * 40.0).round() as u32))),
            "renderDistance" => set(
                "render_distance",
                num.map(|n| json!(n.clamp(2.0, 32.0) as u32)),
            ),
            "simulationDistance" => set(
                "simulation_distance",
                num.map(|n| json!(n.clamp(5.0, 32.0) as u32)),
            ),
            "guiScale" => set("gui_scale", num.map(|n| json!(n.max(0.0) as u32))),
            "gamma" => set("brightness", num.map(|n| json!(n.clamp(0.0, 1.0)))),
            "mouseSensitivity" => set("sensitivity", num.map(|n| json!(n.clamp(0.0, 1.0)))),
            "maxFps" => set(
                "max_framerate",
                num.map(|n| json!(n.clamp(10.0, 260.0) as u32)),
            ),
            "enableVsync" => set("vsync", flag.map(Value::Bool)), // `VsyncMode` loads a flag
            "mipmapLevels" => set("mipmap_levels", num.map(|n| json!(n.clamp(0.0, 4.0) as u8))),
            "biomeBlendRadius" => set("biome_blend", num.map(|n| json!(n.clamp(0.0, 7.0) as u8))),
            "entityDistanceScaling" => {
                set("entity_distance", num.map(|n| json!(n.clamp(0.5, 5.0))))
            }
            "ao" => set("smooth_lighting", flag.map(Value::Bool)),
            "bobView" => set("view_bobbing", flag.map(Value::Bool)),
            "entityShadows" => set("entity_shadows", flag.map(Value::Bool)),
            "particles" => set("particles", num.map(|n| json!(n.clamp(0.0, 2.0) as u8))),
            "fovEffectScale" => set("fov_effect_scale", num.map(|n| json!(n.clamp(0.0, 1.0)))),
            "damageTiltStrength" => set(
                "damage_tilt_strength",
                num.map(|n| json!(n.clamp(0.0, 1.0))),
            ),
            "invertYMouse" => set("invert_mouse_y", flag.map(Value::Bool)),
            "advancedItemTooltips" => set("advanced_item_tooltips", flag.map(Value::Bool)),
            "lang" => set("language", Some(json!(value))),
            _ => {
                if let Some(category) = key.strip_prefix("soundCategory_") {
                    let name = match category {
                        "master" => "master_volume",
                        "music" => "music_volume",
                        "record" => "jukebox_volume",
                        "weather" => "weather_volume",
                        "block" => "blocks_volume",
                        "hostile" => "hostile_volume",
                        "neutral" => "friendly_volume",
                        "player" => "players_volume",
                        "ambient" => "ambient_volume",
                        "voice" => "voice_volume",
                        "ui" => "ui_volume",
                        _ => continue,
                    };
                    set(name, num.map(|n| json!(n.clamp(0.0, 1.0))));
                } else if let Some(action) = key.strip_prefix("key_") {
                    keys.push((action.to_owned(), value.to_owned()));
                }
            }
        }
    }
    // A key binding takes vanilla's key, keeping its controller buttons.
    if let Some(Value::Object(bindings)) = map.get_mut("key_bindings") {
        for (action, key) in keys {
            let Some(Value::Array(inputs)) = bindings.get_mut(&action) else {
                continue;
            };
            inputs.retain(|i| i.as_str().is_some_and(|s| s.starts_with("key.gamepad")));
            if key != "key.keyboard.unknown" {
                inputs.insert(0, json!(key));
            }
        }
    }
    serde_json::from_value(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_options_convert() {
        let settings = convert(
            "fov:0.5\nrenderDistance:16\ngamma:1.0\nbobView:false\nmaxFps:144\n\
             soundCategory_master:0.25\nkey_key.jump:key.keyboard.v\nlang:de_de\n",
        )
        .expect("converts");
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(json["fov"], 90);
        assert_eq!(json["render_distance"], 16);
        assert_eq!(json["view_bobbing"], false);
        assert_eq!(json["max_framerate"], 144);
        assert_eq!(json["master_volume"], 0.25);
        assert_eq!(json["language"], "de_de");
        assert_eq!(json["key_bindings"]["key.jump"][0], "key.keyboard.v");
    }
}
