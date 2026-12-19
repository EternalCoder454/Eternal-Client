mod account;
mod bedrock_screen;
// Eternal: results computed on a worker thread, polled each frame.
pub mod bg_load;
mod credits;
mod debug_options;
// Eternal: options and server list saves, off the main thread.
pub use eternal_client_services::disk_writer; // Eternal: in eternal-client-services (2026-12-16)
// Eternal: GPUI pages inside the game. No screen uses them since Plugins
// joined Settings as a Java-style tab; kept for menus still to come.
mod friends_layout;
mod friends_screen;
pub mod helpers;
mod main_screen;
mod presence;
mod social_screen; // Eternal: the Social Interactions screen // Eternal
// Eternal: the Modrinth pack browser's screens.
pub mod modrinth;
// Eternal: a shader pack's settings screen.
mod keybind_filter;
pub mod options;
mod pack_memory; // Eternal: enabled resource packs survive restarts
mod shader_keys; // Eternal
mod shader_settings; // Eternal
// Eternal: reconnecting from the Disconnected screen.
mod reconnect;
// Eternal: settings profiles.
mod profiles;
// Eternal: the screen after a crash.
mod crashed;
// Eternal: vanilla's options.txt, imported on the first launch.
mod import_vanilla;
mod servers;
mod splash;
mod telemetry_consent; // Eternal: the first start's telemetry question
pub use splash::java_lines;
mod title_screen;
pub mod unfocused_fps; // Eternal
mod world_plugins; // Eternal
pub mod world_server; // Eternal: a world's downloaded server
mod worlds;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use eternal_audio::SoundCategory;
use eternal_client_services::display_mode::DisplayMode;
use eternal_game::client_options::ChatOptions;
// Eternal: in `eternal_game::client_options` (2026-12-15 crate split).
pub use eternal_game::client_options::SkinOptions;
use eternal_input::input::{Action, ControlOptions, KeyBindings};
use eternal_render::renderer::CloudMode;
use eternal_render::renderer::pipelines::menu_overlay::{
    ICON_CHECK, ICON_CODE, ICON_COMMENT, ICON_DOWNLOAD, ICON_ENVELOPE, ICON_GEAR, ICON_GLOBE,
    ICON_LINK, ICON_PAINTBRUSH, ICON_PLAY, ICON_RETRY, ICON_UNIVERSAL_ACCESS, ICON_USER,
    ICON_USERS, MenuElement, SpriteId, TooltipLine,
};
use eternal_resources::ResourceManager;
use eternal_resources::packs::{PackCompat, PackId};
use eternal_text::font::FontOptions;
use pomme_install::client::Channel;
use serde::{Deserialize, Serialize};
use winit::keyboard::KeyCode;

use crate::ui::text_edit::{SystemClipboard, TextFieldState, TextInputEvent};

#[derive(Clone)]
pub struct ResourcePackRow {
    pub id: PackId,
    pub name: String,
    pub description: String,
    pub compat: PackCompat,
    pub is_server: bool,
    pub enabled: bool,
    /// The folder of packs it sits in under `resourcepacks/`, as `PvP` or
    /// `PvP/Old`; `None` at the top.
    pub folder: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    key_bindings: KeyBindings,
    gui_scale: u32,
    render_distance: u32,
    // Renamed when the default became Off, so saves holding the old default
    // of 8 move to Off too.
    #[serde(rename = "chunk_detail_v2", default = "default_chunk_detail")]
    chunk_detail: u32,
    #[serde(default)]
    distant_terrain: u32,
    /// Eternal: generate distant terrain never seen, in singleplayer.
    #[serde(default = "default_true")]
    generate_distant_terrain: bool,
    simulation_distance: u32,
    #[serde(default = "default_fov")]
    fov: u32,
    #[serde(default = "default_fov_effect_scale")]
    fov_effect_scale: f32,
    #[serde(default = "default_damage_tilt_strength")]
    damage_tilt_strength: f32,
    #[serde(default = "default_brightness")]
    brightness: f32,
    #[serde(default = "default_sensitivity")]
    sensitivity: f32,
    #[serde(default)]
    invert_mouse_x: bool,
    #[serde(default)]
    invert_mouse_y: bool,
    #[serde(default = "default_true")]
    view_bobbing: bool,
    #[serde(default = "default_menu_background_blurriness")]
    menu_background_blurriness: u8,
    #[serde(default = "default_chunk_fade")]
    chunk_fade: u8,
    #[serde(default = "default_mipmap_levels")]
    mipmap_levels: u8,
    #[serde(default)]
    particles: u8,
    #[serde(default)]
    show_subtitles: bool,
    #[serde(default)]
    advanced_item_tooltips: bool,
    #[serde(default = "default_true")]
    vignette: bool,
    /// Eternal: what Discord's presence shows.
    #[serde(default)]
    discord: eternal_client_services::discord::DiscordOptions,
    /// Eternal: what telemetry may send; all off until the player says
    /// (`eternal_client_services::telemetry`).
    #[serde(default)]
    telemetry: eternal_client_services::telemetry::TelemetryOptions,
    // Eternal: a pulsing red screen edge below 20% health.
    #[serde(default)]
    low_health_warning: bool,
    #[serde(default = "default_true")]
    entity_shadows: bool,
    #[serde(default = "default_true")]
    entity_culling: bool,
    /// Eternal: Dynamic Lights, 0 Off, 1 Fast, 2 Fancy (`DynamicLightMode`).
    #[serde(default = "default_dynamic_lights")]
    dynamic_lights: u8,
    /// Eternal: Dynamic Lights from entities, not just the local player.
    #[serde(default = "default_true")]
    dynamic_light_entities: bool,
    #[serde(default)]
    leaf_culling: eternal_terrain::chunk::leaf_culling::LeafCulling,
    // Eternal: More Culling toggles.
    #[serde(default = "default_true")]
    beam_culling: bool,
    #[serde(default = "default_true")]
    sign_text_culling: bool,
    #[serde(default = "default_true")]
    frame_culling: bool,
    #[serde(default = "default_true")]
    weather_culling: bool,
    /// Eternal: particles ticked and built off the main thread.
    #[serde(default = "default_true")]
    async_particles: bool,
    /// Eternal: resource packs' connected textures, and connected glass.
    #[serde(default = "default_true")]
    connected_textures: bool,
    #[serde(default = "default_true")]
    connected_glass: bool,
    /// Eternal: resource packs' custom animations (OptiFine's format).
    #[serde(default = "default_true")]
    custom_animations: bool,
    /// Eternal: Better Grass, 0 Off, 1 Fast, 2 Fancy.
    #[serde(default = "default_better_grass")]
    better_grass: u8,
    /// Eternal: emissive textures (`renderer/chunk/ctm/emissive.rs`).
    #[serde(default = "default_true")]
    emissive_textures: bool,
    /// Eternal: resource packs' custom entity models, and random and
    /// emissive entity textures.
    #[serde(default = "default_true")]
    custom_entity_models: bool,
    #[serde(default = "default_true")]
    random_entity_textures: bool,
    /// Eternal: Custom Item Textures (`world/block/cit.rs`).
    #[serde(default = "default_true")]
    custom_item_textures: bool,
    /// Eternal: developer tools, set by hand in options.json.
    #[serde(default)]
    dev_tools: bool,
    /// Eternal: the language's code.
    #[serde(default = "default_language")]
    language: String,
    /// Eternal: Video Settings' options that vanilla has and Pomme stubbed.
    #[serde(default = "default_true")]
    smooth_lighting: bool,
    #[serde(default)]
    fast_leaves: bool,
    #[serde(default = "default_biome_blend")]
    biome_blend: u8,
    // Eternal: Hotbar Height, in GUI pixels (`ui::raised`).
    #[serde(default)]
    hotbar_height: u8,
    #[serde(default = "default_entity_distance")]
    entity_distance: f32,
    #[serde(default = "default_weather_radius")]
    weather_radius: u8,
    #[serde(default = "default_cloud_range")]
    cloud_range: u16,
    #[serde(default = "default_anisotropy")]
    anisotropy: u8,
    #[serde(default)]
    nightly_builds: bool,
    #[serde(default = "default_true")]
    show_autosave_indicator: bool,
    /// Eternal: off by default, as players expect a setting to apply
    /// everywhere. Saved under a new name: the old one, `per_server_settings`,
    /// was on by default and written to every settings file, so a saved
    /// `true` there was rarely the player's choice.
    #[serde(rename = "per_server_settings_v2", default)]
    per_server_settings: bool,
    #[serde(default)]
    vsync: eternal_rhi::vsync_mode::VsyncMode,
    // Eternal: Render Scale (percent) and Upscale Sharpening.
    #[serde(default = "default_render_scale")]
    render_scale: u32,
    #[serde(default)]
    upscale_sharpening: bool,
    #[serde(default = "default_max_framerate")]
    max_framerate: u32,
    #[serde(default)]
    inactivity_fps_limit: InactivityFpsLimit,
    // Eternal: see `unfocused_fps`.
    #[serde(default)]
    unfocused_fps: UnfocusedFps,
    #[serde(default = "default_true")]
    show_online_status: bool,
    /// Eternal: Online Options > Visibility.
    #[serde(default)]
    presence_sharing: crate::online::PresenceSharing,
    /// Eternal: which friends service (`crate::friends`).
    #[serde(default)]
    friends_backend: crate::friends::FriendsBackend,
    /// Eternal: set once a file saved while Microsoft's service was the
    /// default has moved to Eternal Friends ([`move_to_eternal_friends`]).
    #[serde(default)]
    friends_eternal_default: bool,
    #[serde(default = "default_true")]
    show_current_server: bool,
    #[serde(default = "default_true")]
    skin_cape: bool,
    #[serde(default = "default_true")]
    skin_jacket: bool,
    #[serde(default = "default_true")]
    skin_left_sleeve: bool,
    #[serde(default = "default_true")]
    skin_right_sleeve: bool,
    #[serde(default = "default_true")]
    skin_left_pants: bool,
    #[serde(default = "default_true")]
    skin_right_pants: bool,
    #[serde(default = "default_true")]
    skin_hat: bool,
    #[serde(default = "default_true")]
    skin_main_hand_right: bool,
    #[serde(default = "default_volume")]
    master_volume: f32,
    #[serde(default = "default_volume")]
    music_volume: f32,
    #[serde(default = "default_volume")]
    jukebox_volume: f32,
    #[serde(default = "default_volume")]
    weather_volume: f32,
    #[serde(default = "default_volume")]
    blocks_volume: f32,
    #[serde(default = "default_volume")]
    hostile_volume: f32,
    #[serde(default = "default_volume")]
    friendly_volume: f32,
    #[serde(default = "default_volume")]
    players_volume: f32,
    #[serde(default = "default_volume")]
    ambient_volume: f32,
    #[serde(default = "default_volume")]
    voice_volume: f32,
    #[serde(default = "default_volume")]
    ui_volume: f32,
    #[serde(default = "default_cloud_mode")]
    cloud_mode: u8,
    /// The selected shader pack's file or folder name in `shaderpacks/`.
    #[serde(default)]
    shader_pack: Option<String>,
    #[serde(default = "default_attack_indicator")]
    attack_indicator: u8,
    #[serde(default)]
    display_mode: u8,
    #[serde(default)]
    theme: u8,
    #[serde(default)]
    chat: ChatOptions,
    #[serde(default)]
    controls: ControlOptions,
    #[serde(default)]
    force_unicode_font: bool,
    #[serde(default = "default_japanese_glyph_variants")]
    japanese_glyph_variants: bool,
    /// The Direct Connect address, as it was when the screen last closed.
    #[serde(default)]
    last_server: String,
    /// Eternal: the enabled resource packs by location id (`file/<name>`),
    /// low to high, as vanilla's `resourcePacks` option keeps them.
    #[serde(default)]
    resource_packs: Vec<String>,
}

fn default_fov() -> u32 {
    70
}

fn default_max_framerate() -> u32 {
    120
}

/// Top of the Max Framerate slider, where the cap is disabled (matching
/// vanilla, which treats the slider's max as unlimited).
pub const MAX_FRAMERATE_UNLIMITED: u32 = 260;

/// Vanilla `InactivityFpsLimit`: when the frame rate drops for an unattended
/// window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InactivityFpsLimit {
    Minimized,
    #[default]
    Afk,
}

impl InactivityFpsLimit {
    fn cycle(self) -> Self {
        match self {
            Self::Minimized => Self::Afk,
            Self::Afk => Self::Minimized,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Minimized => "Minimized",
            Self::Afk => "AFK",
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            Self::Minimized => "Limits framerate only when the game window is minimized.",
            Self::Afk => {
                "Limits framerate to 30 when the game is not getting any player input for more \
                 than a minute. Further limits it to 10 after 9 more minutes."
            }
        }
    }
}

pub use unfocused_fps::UnfocusedFps; // Eternal

const CHUNK_DETAIL_MIN: u32 = 8;
/// Top of the Chunk Detail slider, where every column meshes at full detail.
pub const CHUNK_DETAIL_OFF: u32 = 49;
const CHUNK_DETAIL_SPAN: f32 = (CHUNK_DETAIL_OFF - CHUNK_DETAIL_MIN) as f32;

/// The Distant Terrain slider's steps past Off: 32 to 256 chunks, 16 apart.
const DISTANT_TERRAIN_STEPS: u32 = 15;
const DISTANT_TERRAIN_STEP: u32 = 16;

/// The Distant Terrain slider step nearest `chunks`: 0 for off, else
/// `1..=DISTANT_TERRAIN_STEPS`.
fn distant_terrain_step(chunks: u32) -> u32 {
    if chunks == 0 {
        return 0;
    }
    ((chunks + DISTANT_TERRAIN_STEP / 2) / DISTANT_TERRAIN_STEP)
        .saturating_sub(1)
        .clamp(1, DISTANT_TERRAIN_STEPS)
}

/// The chunks Distant Terrain slider step `step` draws out to.
fn distant_terrain_chunks(step: u32) -> u32 {
    if step == 0 {
        0
    } else {
        DISTANT_TERRAIN_STEP * (step + 1)
    }
}

fn default_fov_effect_scale() -> f32 {
    1.0
}

fn default_damage_tilt_strength() -> f32 {
    1.0
}

/// Vanilla `gamma`.
fn default_brightness() -> f32 {
    0.5
}

/// Vanilla `menuBackgroundBlurriness`: 0 (off) to 10, default 5.
const MAX_MENU_BACKGROUND_BLURRINESS: u8 = 10;
pub use eternal_render::renderer::gui::DEFAULT_MENU_BACKGROUND_BLURRINESS;

fn default_menu_background_blurriness() -> u8 {
    DEFAULT_MENU_BACKGROUND_BLURRINESS
}

/// Vanilla `chunkSectionFadeInTime`, in twentieths of a second: 0 (none) to
/// 40, default 15 (0.75 s).
const MAX_CHUNK_FADE: u8 = 40;
const DEFAULT_CHUNK_FADE: u8 = 15;
pub const DEFAULT_CHUNK_FADE_MS: u32 = chunk_fade_ms(DEFAULT_CHUNK_FADE);
// Eternal: the terrain buffers' default (eternal-terrain) is the same.
const _: () =
    assert!(DEFAULT_CHUNK_FADE_MS == eternal_terrain::chunk::buffer::DEFAULT_CHUNK_FADE_MS);

fn default_mipmap_levels() -> u8 {
    MAX_MIPMAP_LEVELS
}

/// Vanilla's Mipmap Levels slider runs 0 to 4.
pub const MAX_MIPMAP_LEVELS: u8 = 4;

fn default_chunk_fade() -> u8 {
    DEFAULT_CHUNK_FADE
}

const fn chunk_fade_ms(twentieths: u8) -> u32 {
    twentieths as u32 * 50
}

/// Vanilla's `OptionInstance.UnitDouble` range, for sliders an out-of-range
/// options.json would otherwise feed straight into a render or input curve.
fn unit_range(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

fn default_sensitivity() -> f32 {
    0.5
}

fn default_cloud_mode() -> u8 {
    2
}

fn default_attack_indicator() -> u8 {
    1
}

fn default_language() -> String {
    "en_us".to_owned()
}

// Eternal: Video Settings' defaults, vanilla's.
fn default_biome_blend() -> u8 {
    2
}

fn default_entity_distance() -> f32 {
    1.0
}

fn default_weather_radius() -> u8 {
    10
}

fn default_cloud_range() -> u16 {
    128
}

/// Eternal: Render Scale in whole steps of 10 within 50 to 150.
pub fn snap_render_scale(percent: u32) -> u32 {
    ((percent + 5) / 10 * 10).clamp(50, 150)
}

/// Eternal: Render Scale's default, percent.
fn default_render_scale() -> u32 {
    100
}

fn default_anisotropy() -> u8 {
    1
}

/// Eternal: Dynamic Lights default to Fancy.
fn default_dynamic_lights() -> u8 {
    2
}

fn default_true() -> bool {
    true
}

fn default_better_grass() -> u8 {
    2
}

/// Vanilla reads `Locale.getDefault()`, which follows the OS locale: the
/// POSIX variables (an empty one doesn't count, as in glibc), else on
/// Windows the user's locale, where the variables are usually unset.
fn default_japanese_glyph_variants() -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .or_else(windows_locale)
        .is_some_and(|locale| {
            locale.eq_ignore_ascii_case("ja")
                || locale.starts_with("ja_")
                || locale.starts_with("ja-")
        })
}

/// Eternal: the Windows user's locale name (`ja-JP`).
#[cfg(windows)]
fn windows_locale() -> Option<String> {
    let mut name = [0u16; 85];
    // SAFETY: the buffer holds LOCALE_NAME_MAX_LENGTH (85) units.
    let len = unsafe {
        windows_sys::Win32::Globalization::GetUserDefaultLocaleName(name.as_mut_ptr(), 85)
    };
    (len > 1).then(|| String::from_utf16_lossy(&name[..len as usize - 1]))
}

#[cfg(not(windows))]
fn windows_locale() -> Option<String> {
    None
}

fn default_chunk_detail() -> u32 {
    CHUNK_DETAIL_OFF
}

fn default_volume() -> f32 {
    1.0
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            key_bindings: KeyBindings::default(),
            gui_scale: 0,
            render_distance: 12,
            chunk_detail: CHUNK_DETAIL_OFF,
            distant_terrain: 0,
            generate_distant_terrain: true,
            simulation_distance: 12,
            fov: 70,
            fov_effect_scale: 1.0,
            damage_tilt_strength: 1.0,
            brightness: default_brightness(),
            sensitivity: 0.5,
            invert_mouse_x: false,
            invert_mouse_y: false,
            view_bobbing: true,
            menu_background_blurriness: default_menu_background_blurriness(),
            chunk_fade: default_chunk_fade(),
            mipmap_levels: default_mipmap_levels(),
            particles: 0,
            show_subtitles: false,
            advanced_item_tooltips: false,
            show_autosave_indicator: true,
            per_server_settings: false,
            vignette: true,
            discord: Default::default(),
            telemetry: Default::default(),
            low_health_warning: false,
            entity_shadows: true,
            entity_culling: true,
            dynamic_lights: default_dynamic_lights(),
            dynamic_light_entities: true,
            leaf_culling: Default::default(),
            beam_culling: true,
            sign_text_culling: true,
            frame_culling: true,
            weather_culling: true,
            async_particles: true,
            connected_textures: true,
            connected_glass: true,
            custom_animations: true,
            better_grass: 2,
            emissive_textures: true,
            custom_entity_models: true,
            random_entity_textures: true,
            custom_item_textures: true,
            dev_tools: false,
            language: default_language(),
            smooth_lighting: true,
            fast_leaves: false,
            biome_blend: default_biome_blend(),
            hotbar_height: 0,
            entity_distance: default_entity_distance(),
            weather_radius: default_weather_radius(),
            cloud_range: default_cloud_range(),
            anisotropy: default_anisotropy(),
            nightly_builds: false,
            vsync: eternal_rhi::vsync_mode::VsyncMode::On,
            render_scale: default_render_scale(),
            upscale_sharpening: false,
            max_framerate: 120,
            inactivity_fps_limit: InactivityFpsLimit::default(),
            unfocused_fps: UnfocusedFps::default(),
            show_online_status: true,
            presence_sharing: crate::online::PresenceSharing::default(),
            friends_backend: crate::friends::FriendsBackend::default(),
            friends_eternal_default: true,
            show_current_server: true,
            skin_cape: true,
            skin_jacket: true,
            skin_left_sleeve: true,
            skin_right_sleeve: true,
            skin_left_pants: true,
            skin_right_pants: true,
            skin_hat: true,
            skin_main_hand_right: true,
            master_volume: 1.0,
            music_volume: 1.0,
            jukebox_volume: 1.0,
            weather_volume: 1.0,
            blocks_volume: 1.0,
            hostile_volume: 1.0,
            friendly_volume: 1.0,
            players_volume: 1.0,
            ambient_volume: 1.0,
            voice_volume: 1.0,
            ui_volume: 1.0,
            cloud_mode: 2,
            shader_pack: None,
            attack_indicator: 1,
            display_mode: 0,
            // Eternal: the vanilla look is the default.
            theme: PanoramaTheme::Java.to_u8(),
            chat: ChatOptions::default(),
            controls: ControlOptions::default(),
            force_unicode_font: false,
            japanese_glyph_variants: default_japanese_glyph_variants(),
            last_server: String::new(),
            resource_packs: Vec::new(),
        }
    }
}

/// The chunk detail the options hold, which a headless run meshes with as the
/// window would.
pub fn saved_chunk_detail(game_dir: &Path) -> u32 {
    load_settings(game_dir).chunk_detail
}

fn load_settings(game_dir: &Path) -> Settings {
    // Eternal: a save still queued lands before it's read back.
    disk_writer::flush();
    // Eternal: the first launch takes vanilla's options.txt, kept at once.
    if let Some(settings) = import_vanilla::import(game_dir) {
        let _ = save_settings(game_dir, &settings);
        return settings;
    }
    let path = game_dir.join("options.json");
    // Eternal: read as bytes, so a file saved by an editor with a BOM or in
    // a non-UTF-8 encoding keeps its settings instead of resetting all of
    // them; a file that can't be read at all is copied aside before the
    // next save writes the defaults over it.
    let mut settings = match std::fs::read(&path) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            parse_settings(text.trim_start_matches('\u{feff}'), &path)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(e) => {
            tracing::warn!("Couldn't read {}: {e}; using the defaults", path.display());
            let _ = std::fs::copy(&path, path.with_extension("json.unreadable"));
            Settings::default()
        }
    };
    move_to_eternal_friends(&mut settings);
    settings
}

/// Eternal: the saved settings, keeping every one that still reads. Vanilla
/// `Options.load` reads each option on its own and skips a bad one; here a
/// single bad value (a setting an older version doesn't know the value of,
/// a damaged file) used to reset them all, and the next save wrote the
/// defaults over the file. The file as it was is kept beside it.
fn parse_settings(text: &str, path: &Path) -> Settings {
    use serde_json::Value;
    let error = match serde_json::from_str::<Settings>(text) {
        Ok(settings) => return settings,
        Err(error) => error,
    };
    let kept = path.with_extension("json.unreadable");
    let _ = std::fs::write(&kept, text);
    let Ok(Value::Object(saved)) = serde_json::from_str::<Value>(text) else {
        tracing::warn!(
            "Settings unreadable ({error}); starting from the defaults, the file kept as {}",
            kept.display()
        );
        return Settings::default();
    };
    let Ok(Value::Object(mut merged)) = serde_json::to_value(Settings::default()) else {
        return Settings::default();
    };
    let mut dropped = Vec::new();
    for (key, value) in saved {
        let previous = merged.insert(key.clone(), value);
        if serde_json::from_value::<Settings>(Value::Object(merged.clone())).is_err() {
            match previous {
                Some(previous) => merged.insert(key.clone(), previous),
                None => merged.remove(&key),
            };
            dropped.push(key);
        }
    }
    tracing::warn!(
        "Settings: {} unreadable ({error}), the rest kept; the file as it was is {}",
        dropped.join(", "),
        kept.display()
    );
    serde_json::from_value(Value::Object(merged)).unwrap_or_default()
}

/// Eternal: Microsoft's friends service was the default until Eternal
/// Friends went live, so every saved file names it; once, those move to
/// Eternal Friends. Friends turned off stay off.
fn move_to_eternal_friends(settings: &mut Settings) {
    if !settings.friends_eternal_default {
        if settings.friends_backend == crate::friends::FriendsBackend::Mojang {
            settings.friends_backend = crate::friends::FriendsBackend::Eternal;
        }
        settings.friends_eternal_default = true;
    }
}

/// Eternal: written by [`disk_writer`], so a click saving its option
/// doesn't wait on the disk.
/// Eternal: `--mute`: every sound silent this run, the saved volumes kept.
static MUTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Eternal: silences this run ([`MUTED`]); call before the sound engine
/// starts.
pub fn mute_this_run() {
    MUTED.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn save_settings(game_dir: &Path, settings: &Settings) -> std::io::Result<()> {
    let path = game_dir.join("options.json");
    let json = serde_json::to_string_pretty(settings).map_err(std::io::Error::other);
    match json {
        Ok(json) => disk_writer::write(path, json.into_bytes(), "options"),
        Err(error) => tracing::warn!("Failed to save options to {}: {error}", path.display()),
    }
    Ok(())
}

use helpers::*;
use servers::TextTarget;

use super::common;
use super::common::WHITE;
use super::friends::{self, ActionError, FaceCache, FriendsData};
use super::server_list::{
    Compat, JoinedServer, PingGeneration, PingResults, PingState, ServerEntry, ServerList,
    ServerPackStatus, default_server_name, is_valid_address, ping_all_servers,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PanoramaTheme {
    Pomme,
    Java,
    Bedrock,
}

impl PanoramaTheme {
    pub fn to_u8(self) -> u8 {
        match self {
            Self::Pomme => 0,
            Self::Java => 1,
            Self::Bedrock => 2,
        }
    }

    pub fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Pomme,
            2 => Self::Bedrock,
            // Eternal: 3 was the removed Eternal theme, now Java.
            _ => Self::Java,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FriendTab {
    Friends,
    Requests,
    // Eternal: adding a friend by name has a tab of its own.
    Add,
    /// Eternal: direct and group chats (`friends::chat`).
    Chats,
}

struct ThemeTransition {
    start: Instant,
    target: PanoramaTheme,
    reloaded: bool,
    open_start: Option<Instant>,
}

const CLOSE_DURATION: f32 = 0.5;
const OPEN_DURATION: f32 = 0.5;
const STRIP_COUNT: usize = 14;

pub enum MenuAction {
    None,
    Connect {
        server: JoinedServer,
        username: String,
        /// From the entry's ping, when joining out of the server list.
        protocol: Option<i32>,
    },
    ChangeTheme(PanoramaTheme),
    /// Signed in (`Some`) or out (`None`) from the account screen;
    /// `by_player` unless it's the stored account restored at launch.
    Account {
        account: Option<pomme_auth::AuthAccount>,
        by_player: bool,
    },
    /// Open the singleplayer world in this save folder.
    PlayWorld {
        folder: String,
    },
    Quit,
}

pub struct MainMenuResult {
    pub elements: Vec<MenuElement>,
    pub action: MenuAction,
    // TODO: vanilla `AbstractWidget.handleCursor` wants NOT_ALLOWED over a
    // hovered inactive widget; one bool only says pointer or arrow.
    pub cursor_pointer: bool,
    pub clicked_button: bool,
}

#[derive(Default)]
pub struct MenuInput {
    /// Dedicated Key Binds capture; ordinary menu input is neutral in this
    /// mode.
    pub binding_capture: bool,
    pub binding_presses: Vec<eternal_input::input::InputKey>,
    pub cursor: (f32, f32),
    pub clicked: bool,
    /// Eternal: a right click this frame (a shader option's reset).
    pub right_clicked: bool,
    pub mouse_held: bool,
    /// Ordered key/char events for the focused text field, mirroring vanilla's
    /// `keyPressed` + `charTyped` pair (drained once per frame in
    /// `build_menu_input`).
    pub events: Vec<TextInputEvent>,
    /// Shift held this frame, for Shift+Tab reverse focus and shift-click
    /// select.
    pub shift: bool,
    pub enter: bool,
    pub escape: bool,
    pub tab: bool,
    pub f5: bool,
    /// Net DPad Right minus Left this frame: one step on the press edge, then
    /// auto-repeat. Folded into `arrow_steps`.
    pub gamepad_steps: i32,
    pub scroll_delta: f32,
    /// Seconds since the last frame, clamped against stalls by the app loop.
    /// Only the credits roll accumulates a delta; the other menu animations
    /// time off an anchor `Instant`.
    pub dt: f32,
    /// `CREDITS_KEY_*` masks of the roll's keys. `pressed` carries OS key
    /// repeats, as vanilla's `KeyboardHandler` routes those to `keyPressed`.
    pub credits_keys_down: u8,
    pub credits_keys_pressed: u8,
}

/// `WinScreen.direction`.
pub const CREDITS_KEY_UP: u8 = 1 << 0;
/// `WinScreen.speedupActive`.
pub const CREDITS_KEY_SPACE: u8 = 1 << 1;
/// `WinScreen.speedupModifiers` holds keys 341 / 345, the two Control keys,
/// and counts them.
pub const CREDITS_KEY_CTRL_L: u8 = 1 << 2;
pub const CREDITS_KEY_CTRL_R: u8 = 1 << 3;

impl MenuInput {
    /// Neutral input: builds a screen for its visuals only, with no hover,
    /// click or key state.
    // Eternal: only tests use it since the Friends screen stopped drawing
    // the title screen behind itself.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn backdrop() -> Self {
        Self {
            binding_capture: false,
            binding_presses: Vec::new(),
            cursor: (-1.0, -1.0),
            clicked: false,
            right_clicked: false,
            mouse_held: false,
            events: Vec::new(),
            shift: false,
            enter: false,
            escape: false,
            tab: false,
            f5: false,
            gamepad_steps: 0,
            scroll_delta: 0.0,
            dt: 0.0,
            credits_keys_down: 0,
            credits_keys_pressed: 0,
        }
    }

    /// `InputWithModifiers.isSelection`: Enter / NumpadEnter (folded into
    /// `enter`) or Space with no modifiers activates the focused widget.
    pub fn activate(&self) -> bool {
        self.enter
            || self.events.iter().any(|e| {
                matches!(
                    e,
                    TextInputEvent::Key { code: KeyCode::Space, mods }
                        if !mods.ctrl && !mods.alt && !mods.super_key && !mods.shift
                )
            })
    }

    /// Eternal: net Down minus Up this frame, the arrow keys with their OS
    /// repeats, for picking a row in a list.
    pub fn vertical_steps(&self) -> i32 {
        self.events
            .iter()
            .map(|e| match e {
                TextInputEvent::Key {
                    code: KeyCode::ArrowDown,
                    ..
                } => 1,
                TextInputEvent::Key {
                    code: KeyCode::ArrowUp,
                    ..
                } => -1,
                _ => 0,
            })
            .sum()
    }

    /// Net Right minus Left this frame: arrow-key presses with their OS
    /// repeats, plus the DPad's edge-and-repeat steps
    /// (`AbstractSliderButton.keyPressed`).
    pub fn arrow_steps(&self) -> i32 {
        let keys: i32 = self
            .events
            .iter()
            .map(|e| match e {
                TextInputEvent::Key {
                    code: KeyCode::ArrowRight,
                    ..
                } => 1,
                TextInputEvent::Key {
                    code: KeyCode::ArrowLeft,
                    ..
                } => -1,
                _ => 0,
            })
            .sum();
        keys + self.gamepad_steps
    }
}

/// Vanilla `HeaderAndFooterLayout.DEFAULT_HEADER_AND_FOOTER_HEIGHT`.
const HEADER_FOOTER_H: f32 = 33.0;
const ENTRY_H: f32 = 36.0;
/// `ServerSelectionList` and `WorldSelectionList`'s fill behind a hovered
/// entry's icon.
const ICON_HOVER_FILL: u32 = 0xA090_9090;
/// Inset (GUI units) keeping server-list entry content off the raw row edges.
const SERVER_ENTRY_PAD: f32 = 2.0;
const ROW_W: f32 = 305.0;
const FORM_W: f32 = 200.0;
const BTN_GAP: f32 = 4.0;
const TOP_BTN_W: f32 = 100.0;
const SEP_H: f32 = 2.0;
const FIELD_H: f32 = 20.0;
/// Text a field can show: its width less the 4-unit padding on each side.
const FIELD_TEXT_PAD: f32 = 8.0;

const COL_DIM: [f32; 4] = [0.55, 0.57, 0.69, 1.0];
const COL_DARK_DIM: [f32; 4] = [0.4, 0.42, 0.52, 1.0];
const COL_RED: [f32; 4] = [0.88, 0.25, 0.32, 1.0];
const COL_SEP: [f32; 4] = [1.0, 1.0, 1.0, 0.07];
/// Tint of the "Pomme" wordmark, on the title screen and in the credits roll.
const COL_WORDMARK: [f32; 4] = [0.94, 0.96, 0.99, 0.95];

const DOUBLE_CLICK_MS: u128 = 400;

/// What vanilla `DisconnectedScreen` is built with: its title, the reason,
/// and its button's text and target, which don't always agree (a lost
/// singleplayer connection says "Back to Server List" and opens the title
/// screen).
// TODO: with multiplayer disabled (`allowsMultiplayer`) the button is
// `gui.toTitle` and opens the title screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disconnection {
    title: &'static str,
    reason: String,
    button: &'static str,
    back: DisconnectBack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DisconnectBack {
    Title,
    ServerList,
    WorldList,
}

impl DisconnectBack {
    fn screen(self) -> Screen {
        match self {
            Self::Title => Screen::Main,
            Self::ServerList => Screen::ServerList,
            Self::WorldList => Screen::WorldList,
        }
    }
}

/// `disconnect.lost`'s title.
const LOST_TITLE: &str = "Connection Lost";

/// `gui.toMenu`, `DisconnectedScreen`'s default button.
const TO_SERVER_LIST: &str = "Back to Server List";

impl Disconnection {
    /// `ConnectScreen` and the login listener: `connect.failed`, back to the
    /// screen the connection started from.
    // TODO: a quick play connection's `quickplay.error.title`, back to the
    // title screen.
    pub fn connect_failed(reason: String, singleplayer: bool) -> Self {
        Self::server("Failed to connect to the server", reason, singleplayer)
    }

    /// `ClientCommonPacketListenerImpl.createDisconnectScreen`:
    /// `disconnect.lost`, back to the server list when there was a server
    /// entry, else the title screen.
    pub fn lost(reason: String, singleplayer: bool) -> Self {
        Self::server(LOST_TITLE, reason, singleplayer)
    }

    fn server(title: &'static str, reason: String, singleplayer: bool) -> Self {
        Self {
            title,
            reason,
            button: TO_SERVER_LIST,
            back: if singleplayer {
                DisconnectBack::Title
            } else {
                DisconnectBack::ServerList
            },
        }
    }

    /// A world that couldn't be opened, `gui.toWorld` back to the world
    /// list: `QuickPlay.joinSingleplayerWorld`'s screen for a quick play
    /// launch, else titled `selectWorld.access_failure`.
    // TODO: vanilla shows a world picked from the list failing as a toast
    // of that title over the world list, not a screen.
    pub fn world(reason: String, quick_play: bool) -> Self {
        Self {
            title: if quick_play {
                "Failed to Quick Play"
            } else {
                "Failed to access world"
            },
            reason,
            button: "Back to World List",
            back: DisconnectBack::WorldList,
        }
    }
}

#[derive(Debug)]
pub enum Screen {
    Main,
    Account,
    ServerList,
    WorldList,
    CreateWorld,
    EditWorld(String),
    ConfirmDeleteWorld(String),
    Friends,
    /// Eternal: vanilla's Social Interactions screen.
    Social,
    ConfirmDelete(usize),
    DirectConnect,
    AddServer,
    EditServer(usize),
    Disconnected(Disconnection),
    Options,
    OptionsOnline,
    OptionsVideo,
    /// Pomme's own settings and their category screens (Pomme-only).
    OptionsSkinCustomization,
    OptionsMusicSounds,
    OptionsControls,
    OptionsMouse,
    OptionsKeybinds,
    OptionsFontSettings,
    // Eternal: the Language screen, back now that it chooses.
    OptionsLanguage,
    // Eternal: after a crash, its report and panic line.
    Crashed(PathBuf, String),
    /// Eternal: the first start's telemetry question.
    TelemetryConsent,
    OptionsChatSettings,
    OptionsResourcePacks,
    /// Eternal: the Modrinth browser and one of its projects.
    ModrinthBrowse,
    ModrinthProject,
    /// Eternal: a singleplayer world's server: Edit World's Server
    /// Settings, the Modrinth add-on picker, and the config editor.
    WorldServer(String),
    WorldAddons,
    WorldConfigs,
    /// Eternal: the selected shader pack's settings.
    ShaderSettings,
    OptionsAccessibility,
    OptionsCredits,
    /// Eternal: turning plugins on and off.
    OptionsPlugins,
    /// Eternal: Zoom's settings (`eternal_input::zoom`), a tab of Settings.
    OptionsZoom,
    CreditsRoll,
    DebugOptions,
}

impl Screen {
    fn clone_screen(&self) -> Self {
        match self {
            Self::Main => Self::Main,
            Self::Friends => Self::Friends,
            Self::Social => Self::Social,
            Self::Account => Self::Account,
            Self::Options => Self::Options,
            Self::OptionsOnline => Self::OptionsOnline,
            Self::OptionsVideo => Self::OptionsVideo,
            Self::OptionsSkinCustomization => Self::OptionsSkinCustomization,
            Self::OptionsMusicSounds => Self::OptionsMusicSounds,
            Self::OptionsControls => Self::OptionsControls,
            Self::OptionsMouse => Self::OptionsMouse,
            Self::OptionsKeybinds => Self::OptionsKeybinds,
            Self::OptionsFontSettings => Self::OptionsFontSettings,
            Self::OptionsLanguage => Self::OptionsLanguage,
            Self::Crashed(path, summary) => Self::Crashed(path.clone(), summary.clone()),
            Self::TelemetryConsent => Self::TelemetryConsent,
            Self::OptionsChatSettings => Self::OptionsChatSettings,
            Self::OptionsResourcePacks => Self::OptionsResourcePacks,
            Self::ModrinthBrowse => Self::ModrinthBrowse,
            Self::ModrinthProject => Self::ModrinthProject,
            Self::ShaderSettings => Self::ShaderSettings,
            Self::OptionsAccessibility => Self::OptionsAccessibility,
            Self::OptionsCredits => Self::OptionsCredits,
            Self::OptionsPlugins => Self::OptionsPlugins,
            Self::OptionsZoom => Self::OptionsZoom,
            Self::CreditsRoll => Self::CreditsRoll,
            Self::DebugOptions => Self::DebugOptions,
            Self::ServerList => Self::ServerList,
            Self::WorldList => Self::WorldList,
            Self::CreateWorld => Self::CreateWorld,
            Self::EditWorld(f) => Self::EditWorld(f.clone()),
            Self::WorldServer(f) => Self::WorldServer(f.clone()),
            Self::WorldAddons => Self::WorldAddons,
            Self::WorldConfigs => Self::WorldConfigs,
            Self::ConfirmDeleteWorld(f) => Self::ConfirmDeleteWorld(f.clone()),
            Self::DirectConnect => Self::DirectConnect,
            Self::AddServer => Self::AddServer,
            Self::ConfirmDelete(i) => Self::ConfirmDelete(*i),
            Self::EditServer(i) => Self::EditServer(*i),
            Self::Disconnected(d) => Self::Disconnected(d.clone()),
        }
    }
}

/// Returns true once `count` has held steady for 500ms since it last changed —
/// debounces favicon / friend-face atlas rebuilds.
fn atlas_dirty(count: usize, last: &mut usize, since: &mut Option<Instant>) -> bool {
    if count != *last {
        *last = count;
        *since = Some(Instant::now());
        false
    } else if let Some(t) = *since {
        if t.elapsed().as_millis() >= 500 {
            *since = None;
            true
        } else {
            false
        }
    } else {
        false
    }
}

#[cfg(test)]
mod skin_options_tests {
    use super::SkinOptions;

    #[test]
    fn model_parts_set_vanillas_bits() {
        assert_eq!(SkinOptions::default().model_parts(), 0x7f);
        let none = SkinOptions {
            cape: false,
            jacket: false,
            left_sleeve: false,
            right_sleeve: false,
            left_pants: false,
            right_pants: false,
            hat: false,
            ..SkinOptions::default()
        };
        assert_eq!(none.model_parts(), 0);
        let hat_and_left_sleeve = SkinOptions {
            left_sleeve: true,
            hat: true,
            ..none
        };
        assert_eq!(hat_and_left_sleeve.model_parts(), 0b100_0100);
    }
}

pub struct MainMenu {
    action_binding: Option<Action>,
    username: String,
    version: String,
    screen: Screen,
    server_list: ServerList,
    selected_server: Option<usize>,
    world_list: crate::ui::world_list::WorldList,
    // Eternal: the world scan under way off the main thread; `true` when it
    // is the one the Singleplayer button opened (an empty result then goes
    // to Create New World).
    world_scan: Option<(bg_load::BgLoad<crate::ui::world_list::WorldList>, bool)>,
    /// Eternal: the worlds' `icon.png`s, read after a scan: loading, then
    /// the pictures (atlas key `world/<folder>`), and whether this visit
    /// has put them in the menu's picture atlas.
    world_icon_load: Option<bg_load::BgLoad<Vec<(String, Vec<u8>, u32)>>>,
    world_icons: Vec<(String, Vec<u8>, u32)>,
    world_icons_uploaded: bool,
    /// Keyed by folder name, not row index: filtering rebuilds the rows every
    /// frame, so an index would follow the filter rather than the world.
    selected_world: Option<String>,
    world_search: TextFieldState,
    // Eternal: Multiplayer search and pinned servers.
    server_search: TextFieldState,
    server_pins: crate::ui::server_pins::ServerPins,
    world_name: TextFieldState,
    world_seed: TextFieldState,
    create: worlds::CreateWorldState,
    saves_dir: PathBuf,
    /// Eternal: the plugins folder, and the Plugins page's list (copied in
    /// by the app while it shows) and the switches made on it, for the app
    /// to apply.
    plugins_dir: PathBuf,
    pub plugin_entries: Vec<crate::plugins::PluginEntry>,
    pub plugin_toggles: Vec<(String, bool)>,
    /// The Zoom settings screen's copy of `config/zoom.json`.
    zoom_settings: Option<eternal_input::zoom::Settings>,
    /// Zoom settings changed on the Zoom tab, for the game to take.
    zoom_settings_changed: Option<eternal_input::zoom::Settings>,
    edit_name: TextFieldState,
    edit_address: TextFieldState,
    /// The add or edit server screen's `CycleButton`.
    edit_pack_status: ServerPackStatus,
    last_mp_ip: String,
    // Eternal: enabled resource packs by location id, saved in options.
    saved_resource_packs: Vec<String>,
    ping_results: PingResults,
    ping_generation: PingGeneration,
    /// Eternal: when the title screen first drew, for pre-pinging the
    /// server list a moment later; `None` once that's done.
    preping_after: Option<Instant>,
    access_token: Option<String>,
    friends_data: FriendsData,
    face_cache: FaceCache,
    last_face_count: usize,
    face_dirty_since: Option<Instant>,
    friend_tab: FriendTab,
    add_friend_name: TextFieldState,
    // Eternal: the Friends screen's search and sent-request note.
    friends_ui: friends_screen::FriendsUi,
    // Eternal: the Social Interactions screen's state.
    social_ui: social_screen::SocialUi,
    action_error: ActionError,
    pending_remove: Option<(String, String)>,
    /// Eternal: a world-list failure (vanilla's delete-failure toast),
    /// shown in red in place of the title for a few seconds.
    world_list_error: Option<(String, Instant)>,
    /// Eternal: a world screen's good news (a backup made), in green where
    /// an error shows red.
    world_list_note: Option<(String, Instant)>,
    /// Eternal: Edit World's Make Backup, zipping on a worker thread: the
    /// backup's file name and size, or why it failed.
    world_backup: Option<bg_load::BgLoad<Result<(String, u64), String>>>,
    account_store: Arc<dyn pomme_auth::SecretStore>,
    /// The stored account `--account` asked to restore.
    pub preferred_account: Option<String>,
    sign_in: Arc<parking_lot::RwLock<account::SignIn>>,
    sign_in_task: Option<tokio::task::JoinHandle<()>>,
    /// The newest sign-in attempt; see `SignInProgress`.
    sign_in_attempt: Arc<std::sync::atomic::AtomicU64>,
    /// No launcher passed an account, so the menu is behind sign-in.
    account_required: bool,
    rt: Arc<tokio::runtime::Runtime>,
    links_open: bool,
    theme_open: bool,
    /// The open title-screen dropdown's list as last drawn, which the
    /// buttons under it don't see the cursor through.
    dropdown_rect: Option<[f32; 4]>,
    /// Return target for Language/Accessibility, which open from both the
    /// title-screen icon row and the Options grid, and for Chat Settings,
    /// which also open from chat.
    settings_back: Screen,
    /// Eternal: where Key Binds returns to: Options, or Settings' Controls
    /// or Plugins tab.
    keybinds_back: Screen,
    theme: PanoramaTheme,
    transition: Option<ThemeTransition>,
    /// Where `pomme_install::bedrock` installs the Bedrock theme's files.
    bedrock_dir: PathBuf,
    bedrock: Arc<parking_lot::Mutex<BedrockDownload>>,
    /// Bedrock was the last theme picked, so its download switches to it.
    bedrock_pending: bool,
    /// Where the Bedrock title screen last placed its skin model.
    bedrock_skin: Option<eternal_render::renderer::MenuSkin>,
    /// The signed-in player's undashed UUID, whose face the Bedrock Profile
    /// button shows.
    player_face: Option<String>,
    scroll_offset: f32,
    /// Eternal: the wheel's glide over `scroll_offset` ([`Self::glide_list`]).
    glide: crate::ui::anim::Glide,
    /// Eternal: when the screen of this `screen_gen` opened, for its fade.
    opened: (u32, std::time::Instant),
    /// The cursor's last y while a list's scrollbar is held.
    scrollbar_drag: Option<f32>,
    /// The furthest the open draggable list scrolls.
    #[cfg(feature = "test-harness")]
    scroll_max: f32,
    /// Which text field of the current form has keyboard focus (index within
    /// the form). Separate from `focus` (button/widget focus ring).
    focused_field: Option<u8>,
    /// Eternal: a text field took a click this frame, so no button keeps
    /// focus (vanilla `ContainerEventHandler.setFocused`); a Space typed
    /// there then can't fire the button clicked before.
    field_clicked: bool,
    /// Eternal: Tab moved a form's text field this frame (`cycle_fields`),
    /// so `focus_advance` leaves it focused.
    tab_cycled_fields: bool,
    last_field_click_time: Instant,
    last_field_click: Option<u8>,
    /// Ctrl+Z history per field index (pomme extra; vanilla EditBox has none).
    field_undo_stack: Vec<(u8, String)>,
    /// Keyboard focus index into the current screen's focusable widgets
    /// (buttons and sliders). `focusable_count` records how many the last
    /// frame built, so Tab can wrap before the count for this frame is known.
    focus: Option<usize>,
    focusable_count: usize,
    /// Bumped by `set_screen`, so a frame that swapped screens mid-build
    /// doesn't write its focus into the new screen.
    screen_gen: u32,
    last_click_time: Instant,
    /// Steady clock for label scroll animation.
    created: Instant,
    credits_roll: crate::ui::credits_roll::CreditsRoll,
    last_click_index: Option<usize>,
    pub gui_scale_setting: u32,
    pub render_distance: u32,
    /// Radius of full-detail meshing (LOD 0), in chunks; coarser LODs start
    /// beyond it. Pomme-custom: vanilla has no LOD, this buys its look back
    /// within a VRAM budget.
    pub chunk_detail: u32,
    /// How far distant terrain draws, in chunks, 0 for off. Pomme-custom:
    /// the chunks the server forgets, drawn coarsely past the loaded ones.
    pub distant_terrain: u32,
    /// Eternal: in singleplayer, the land past what was seen generated from
    /// the world's seed, out to `distant_terrain`.
    pub generate_distant_terrain: bool,
    pub simulation_distance: u32,
    /// Server-announced view distance cap; 0 when unknown (slider runs 2..32).
    pub server_render_distance: u32,
    pub fov: u32,
    /// FOV Effects slider fraction (0..1); squared by `fov_effect()`.
    pub fov_effect_scale: f32,
    pub damage_tilt_strength: f32,
    /// The Brightness option (vanilla `gamma`), 0..1.
    pub brightness: f32,
    pub sensitivity: f32,
    pub invert_mouse_x: bool,
    pub invert_mouse_y: bool,
    pub view_bobbing: bool,
    /// The Menu Background Blur radius (vanilla `MenuBlurRadius`), 0 for off.
    pub menu_background_blurriness: u8,
    /// How long a section fades in, in twentieths of a second.
    chunk_fade: u8,
    /// Vanilla `Options.mipmapLevels`, 0 to 4.
    pub mipmap_levels: u8,
    /// Vanilla `ParticleStatus`: 0 All, 1 Decreased, 2 Minimal.
    pub particles: u8,

    pub show_subtitles: bool,
    /// Vanilla `Options.advancedItemTooltips`.
    pub advanced_item_tooltips: bool,
    pub show_autosave_indicator: bool,
    /// Eternal: servers remember their shader pack, render distance and
    /// distant terrain (`ui/server_presets.rs`).
    pub per_server_settings: bool,
    server_presets: crate::ui::server_presets::ServerPresets,
    active_preset: Option<crate::ui::server_presets::ActivePreset>,
    pub vignette: bool,
    /// Eternal: what Discord's presence shows
    /// (`eternal_client_services::discord`).
    pub discord: eternal_client_services::discord::DiscordOptions,
    /// Eternal: what telemetry may send (`eternal_client_services::telemetry`).
    pub telemetry: eternal_client_services::telemetry::TelemetryOptions,
    /// Eternal: the low-health screen edge warning.
    pub low_health_warning: bool,
    pub entity_shadows: bool,
    /// Eternal: hide entities the terrain hides from the camera.
    pub entity_culling: bool,
    /// Eternal: Dynamic Lights, 0 Off, 1 Fast, 2 Fancy (`DynamicLightMode`).
    pub dynamic_lights: u8,
    /// Eternal: entities give off dynamic light, not just the local player.
    pub dynamic_light_entities: bool,
    /// Eternal: skip leaf faces buried deep in a canopy
    /// (`renderer::chunk::mesher::LEAF_CULL_DEPTH`).
    pub leaf_culling: eternal_terrain::chunk::leaf_culling::LeafCulling,
    /// Eternal: More Culling's beam, sign text, frame and weather toggles
    /// (`renderer::cull_options`).
    pub beam_culling: bool,
    pub sign_text_culling: bool,
    pub frame_culling: bool,
    pub weather_culling: bool,
    /// Eternal: Async Particles (`eternal_game::particle::set_async`).
    pub async_particles: bool,
    /// Eternal: resource packs' connected textures and built-in connected
    /// glass (`renderer::chunk::ctm`).
    pub connected_textures: bool,
    pub connected_glass: bool,
    /// Eternal: resource packs' custom animations.
    pub custom_animations: bool,
    /// Eternal: Better Grass, 0 Off, 1 Fast, 2 Fancy.
    pub better_grass: u8,
    /// Eternal: emissive textures (`renderer::chunk::ctm`).
    pub emissive_textures: bool,
    /// Eternal: resource packs' custom entity models and random and emissive
    /// entity textures (`renderer::optifine_entity`).
    pub custom_entity_models: bool,
    pub random_entity_textures: bool,
    pub custom_item_textures: bool,
    /// Eternal: Video Settings' Smooth Lighting, Fast leaves, Biome Blend
    /// radius, Entity Distance scale, Weather Radius, Cloud Range (chunks)
    /// and Anisotropic Filtering (samples, 1 off).
    pub smooth_lighting: bool,
    pub fast_leaves: bool,
    pub biome_blend: u8,
    /// Eternal: Hotbar Height, in GUI pixels.
    pub hotbar_height: u8,
    /// Eternal: the language's code (`lang::set_language`).
    pub language: String,
    pub entity_distance: f32,
    pub weather_radius: u8,
    pub cloud_range: u16,
    pub anisotropy: u8,
    /// Eternal: developer tools such as the pause menu's Benchmark. Only
    /// `"dev_tools": true` in options.json turns them on.
    pub dev_tools: bool,
    /// Eternal: the Disconnected screen's reconnect count.
    reconnect: reconnect::Reconnect,
    /// Eternal: the stored accounts (uuid, name) the Account screen offers
    /// to switch to, read as it opens.
    stored_accounts: Vec<(String, String)>,
    // Eternal: the credential store read under way off the main thread.
    stored_accounts_load: Option<bg_load::BgLoad<Vec<(String, String)>>>,
    /// Whether updates follow master's nightly builds (Pomme-only).
    nightly_builds: bool,
    pub vsync: eternal_rhi::vsync_mode::VsyncMode,
    /// Eternal: the 3D world's size as a percent of the window, 50 to 150
    /// in steps of 10.
    pub render_scale: u32,
    /// Eternal: sharpens the world when it is scaled.
    pub upscale_sharpening: bool,
    pub max_framerate: u32,
    pub inactivity_fps_limit: InactivityFpsLimit,
    /// Eternal: see `unfocused_fps`.
    pub unfocused_fps: UnfocusedFps,
    pub debug_entries: crate::ui::debug_entries::DebugEntries,
    pub show_online_status: bool,
    /// Eternal: what friends may see; see `presence.rs`.
    pub presence_sharing: crate::online::PresenceSharing,
    presence_poster: crate::online::PresencePoster,
    /// Eternal: `friends_backend` in `options.json`.
    pub friends_backend: crate::friends::FriendsBackend,
    pub show_current_server: bool,
    pub master_volume: f32,
    pub music_volume: f32,
    pub jukebox_volume: f32,
    pub weather_volume: f32,
    pub blocks_volume: f32,
    pub hostile_volume: f32,
    pub friendly_volume: f32,
    pub players_volume: f32,
    pub ambient_volume: f32,
    pub voice_volume: f32,
    pub ui_volume: f32,
    skin_cape: bool,
    skin_jacket: bool,
    skin_left_sleeve: bool,
    skin_right_sleeve: bool,
    skin_left_pants: bool,
    skin_right_pants: bool,
    skin_hat: bool,
    skin_main_hand_right: bool,
    pub display_mode: DisplayMode,
    pub cloud_mode: CloudMode,
    /// The selected shader pack, by its name in [`Self::shader_packs_dir`].
    pub shader_pack: Option<String>,
    pub shader_packs_dir: PathBuf,
    pub attack_indicator: crate::ui::hud::AttackIndicatorMode,
    /// `AbstractSliderButton.canChangeValue` for the focused slider: armed
    /// when focus lands on it, toggled by Enter/Space, gates Left/Right.
    slider_can_change_value: bool,
    pub chat_options: ChatOptions,
    pub controls: ControlOptions,
    pub force_unicode_font: bool,
    pub japanese_glyph_variants: bool,
    active_slider: Option<&'static str>,
    /// Eternal: Video Settings' open tab.
    video_tab: options::video_settings::VideoTab,
    settings_dir: PathBuf,
    /// Set by slider drags, written by `flush_settings`.
    settings_dirty: bool,
    /// The options were saved, so the game should broadcast them.
    options_saved: bool,
    bench_render_distance: crate::benchmark::BenchRenderDistance,
    /// `SplashManager`'s list, replaced on every resource reload.
    splashes: Vec<String>,
    /// The title screen's splash line. `None` renders nothing.
    pub splash: Option<String>,
    menu_open_time: Option<Instant>,
    last_favicon_count: usize,
    favicon_dirty_since: Option<Instant>,
    pub active_packs: Vec<ResourcePackRow>,
    pub available_packs: Vec<ResourcePackRow>,
    pub resource_completion_revision: u64,
    pub asset_reload_revision: u64,
    pub packs_dir: PathBuf,
    pub pack_toggle: Option<(PackId, bool)>,
    pub rescan_packs: bool,
    // Eternal: the pack folder scan under way off the main thread; the
    // catalog rebuild waits for it.
    pub pack_scan: Option<bg_load::BgLoad<Vec<eternal_resources::packs::ScannedPack>>>,
    /// Folders of packs opened in the Available list.
    open_pack_folders: std::collections::HashSet<String>,
    pub reload_assets: bool,
    /// Set by a Font Settings toggle, applied by `AppCore::apply_font_options`.
    pub reload_fonts: bool,
    pack_search: TextFieldState,
    // Eternal: the Modrinth browser's search box and state.
    modrinth_search: TextFieldState,
    pub modrinth: modrinth::ModrinthUi,
    // Eternal: the shader settings screen's state.
    shader_settings: shader_settings::ShaderSettingsUi,
    debug_search: TextFieldState,
    /// Eternal: Key Binds' search.
    keybind_search: TextFieldState,
    /// Eternal: the shader keys' state.
    pub shader_keys: shader_keys::ShaderKeyState,
    /// Eternal: the Key Binds search last drawn, to scroll back to the top
    /// when it changes.
    keybind_seen: String,
    /// Eternal: Options' search over every settings screen.
    settings_search: options::video_settings::settings_search::Ui,
    /// Eternal: the settings profile being renamed, and its name field.
    renaming_profile: Option<String>,
    profile_name: TextFieldState,
    /// Eternal: the world server pages, with their Java Arguments and
    /// add-on search fields.
    pub world_server: world_server::WorldServerUi,
    java_args: TextFieldState,
    addon_search: TextFieldState,
}

/// Vanilla EditBox max lengths (UTF-16 units): server name uses the EditBox
/// default (`EditBox.maxLength = 32`), the address is `128` per
/// `ManageServerScreen`/`DirectJoinServerScreen`. Friend name has no vanilla
/// analog, so cap at a Minecraft username length.
const MAX_NAME: usize = 32;
const MAX_ADDRESS: usize = 128;
const MAX_FRIEND: usize = 16;
const MAX_SEARCH: usize = 128;

impl MainMenu {
    pub fn new(
        game_dir: &Path,
        bedrock_dir: PathBuf,
        rt: Arc<tokio::runtime::Runtime>,
        username: String,
        version: String,
        access_token: Option<String>,
        key_bindings: &mut KeyBindings,
    ) -> Self {
        let server_list = ServerList::load(game_dir);
        let saves_dir = crate::ui::world_list::saves_dir(game_dir);
        // Servers ping lazily as their rows draw (build_server_list), not at
        // boot.
        let ping_results: PingResults = Default::default();
        let settings = load_settings(game_dir);
        // Eternal: telemetry sends only what the saved answer allows.
        eternal_client_services::telemetry::set_options(&settings.telemetry);
        *key_bindings = settings.key_bindings;
        let mut menu = Self {
            action_binding: None,
            username,
            version,
            // Eternal: the crash screen first, after a crash.
            screen: crashed::startup_screen(game_dir, settings.telemetry.asked),
            server_list,
            selected_server: None,
            plugins_dir: crate::plugins::plugins_dir(game_dir),
            plugin_entries: Vec::new(),
            plugin_toggles: Vec::new(),
            zoom_settings: None,
            zoom_settings_changed: None,
            // Eternal: scanned when the list opens, off the main thread.
            world_list: crate::ui::world_list::WorldList::empty(&saves_dir),
            world_scan: None,
            world_icon_load: None,
            world_icons: Vec::new(),
            world_icons_uploaded: false,
            selected_world: None,
            world_search: TextFieldState::new(MAX_SEARCH),
            server_search: TextFieldState::new(MAX_SEARCH), // Eternal
            server_pins: crate::ui::server_pins::ServerPins::load(game_dir), // Eternal
            world_name: TextFieldState::new(MAX_NAME),
            world_seed: TextFieldState::new(MAX_NAME),
            create: worlds::CreateWorldState::default(),
            saves_dir,
            edit_name: TextFieldState::new(MAX_NAME),
            edit_address: TextFieldState::new(MAX_ADDRESS),
            edit_pack_status: ServerPackStatus::default(),
            saved_resource_packs: settings.resource_packs.clone(), // Eternal
            last_mp_ip: settings.last_server,
            ping_results,
            ping_generation: Default::default(),
            preping_after: Some(Instant::now()),
            access_token,
            friends_data: Default::default(),
            face_cache: Default::default(),
            last_face_count: 0,
            face_dirty_since: None,
            friend_tab: FriendTab::Friends,
            add_friend_name: TextFieldState::new(MAX_FRIEND),
            friends_ui: friends_screen::FriendsUi::new(MAX_SEARCH),
            social_ui: social_screen::SocialUi::new(MAX_SEARCH),
            action_error: Default::default(),
            pending_remove: None,
            world_list_error: None,
            world_list_note: None,
            world_backup: None,
            account_store: Arc::from(eternal_client_services::account::store(game_dir)),
            preferred_account: None,
            sign_in: Default::default(),
            sign_in_task: None,
            sign_in_attempt: Default::default(),
            account_required: false,
            rt,
            links_open: false,
            theme_open: false,
            dropdown_rect: None,
            settings_back: Screen::Main,
            keybinds_back: Screen::OptionsControls,
            theme: PanoramaTheme::from_u8(settings.theme),
            transition: None,
            bedrock_dir,
            bedrock: Arc::new(parking_lot::Mutex::new(BedrockDownload::Idle)),
            bedrock_pending: false,
            bedrock_skin: None,
            player_face: None,
            scroll_offset: 0.0,
            glide: crate::ui::anim::Glide::default(),
            opened: (0, std::time::Instant::now()),
            scrollbar_drag: None,
            #[cfg(feature = "test-harness")]
            scroll_max: 0.0,
            focused_field: None,
            field_clicked: false,
            tab_cycled_fields: false,
            last_field_click_time: Instant::now(),
            last_field_click: None,
            field_undo_stack: Vec::new(),
            focus: None,
            focusable_count: 0,
            screen_gen: 0,
            last_click_time: Instant::now(),
            created: Instant::now(),
            credits_roll: crate::ui::credits_roll::CreditsRoll::new(false, 0.0),
            last_click_index: None,
            gui_scale_setting: settings.gui_scale,
            render_distance: settings.render_distance,
            chunk_detail: settings.chunk_detail,
            distant_terrain: distant_terrain_chunks(distant_terrain_step(settings.distant_terrain)),
            generate_distant_terrain: settings.generate_distant_terrain,
            simulation_distance: settings.simulation_distance,
            server_render_distance: 0,
            fov: settings.fov,
            fov_effect_scale: settings.fov_effect_scale,
            damage_tilt_strength: unit_range(settings.damage_tilt_strength),
            brightness: unit_range(settings.brightness),
            // Cubed by the look curve, so an out-of-range value reaches
            // infinity and leaves the look direction NaN for good.
            sensitivity: unit_range(settings.sensitivity),
            invert_mouse_x: settings.invert_mouse_x,
            invert_mouse_y: settings.invert_mouse_y,
            view_bobbing: settings.view_bobbing,
            menu_background_blurriness: settings
                .menu_background_blurriness
                .min(MAX_MENU_BACKGROUND_BLURRINESS),
            chunk_fade: settings.chunk_fade.min(MAX_CHUNK_FADE),
            mipmap_levels: {
                let levels = settings.mipmap_levels.min(MAX_MIPMAP_LEVELS);
                eternal_terrain::chunk::atlas::set_mipmap_levels(u32::from(levels));
                levels
            },
            particles: {
                let status = settings.particles.min(2);
                eternal_game::particle::set_status(status);
                status
            },
            show_subtitles: settings.show_subtitles,
            advanced_item_tooltips: settings.advanced_item_tooltips,
            show_autosave_indicator: settings.show_autosave_indicator,
            per_server_settings: settings.per_server_settings,
            server_presets: crate::ui::server_presets::ServerPresets::load(game_dir),
            active_preset: None,
            vignette: settings.vignette,
            discord: settings.discord.clone(),
            telemetry: settings.telemetry.clone(),
            low_health_warning: settings.low_health_warning,
            entity_shadows: settings.entity_shadows,
            entity_culling: settings.entity_culling,
            dynamic_lights: settings.dynamic_lights,
            dynamic_light_entities: settings.dynamic_light_entities,
            leaf_culling: settings.leaf_culling,
            beam_culling: settings.beam_culling,
            sign_text_culling: settings.sign_text_culling,
            frame_culling: settings.frame_culling,
            weather_culling: settings.weather_culling,
            async_particles: settings.async_particles,
            connected_textures: settings.connected_textures,
            connected_glass: settings.connected_glass,
            custom_animations: {
                eternal_terrain::custom_anim::set_enabled(settings.custom_animations);
                settings.custom_animations
            },
            better_grass: settings.better_grass.min(2),
            emissive_textures: settings.emissive_textures,
            custom_entity_models: settings.custom_entity_models,
            random_entity_textures: settings.random_entity_textures,
            custom_item_textures: settings.custom_item_textures,
            dev_tools: settings.dev_tools,
            reconnect: Default::default(),
            stored_accounts: Vec::new(),
            stored_accounts_load: None,
            language: {
                eternal_text::lang::set_language(&settings.language);
                eternal_text::lang::take_unsent();
                settings.language.clone()
            },
            smooth_lighting: settings.smooth_lighting,
            fast_leaves: settings.fast_leaves,
            biome_blend: settings.biome_blend.min(7),
            hotbar_height: settings.hotbar_height.min(crate::ui::raised::MAX),
            entity_distance: settings.entity_distance.clamp(0.5, 5.0),
            weather_radius: settings.weather_radius.clamp(3, 10),
            cloud_range: settings.cloud_range.max(2),
            anisotropy: {
                let samples = settings.anisotropy.clamp(1, 16);
                eternal_terrain::chunk::atlas::set_anisotropy(u32::from(samples));
                samples
            },
            nightly_builds: settings.nightly_builds,
            vsync: settings.vsync,
            render_scale: snap_render_scale(settings.render_scale),
            upscale_sharpening: settings.upscale_sharpening,
            max_framerate: settings.max_framerate,
            inactivity_fps_limit: settings.inactivity_fps_limit,
            unfocused_fps: settings.unfocused_fps,
            debug_entries: crate::ui::debug_entries::DebugEntries::load(game_dir),
            show_online_status: settings.show_online_status,
            presence_sharing: settings.presence_sharing,
            presence_poster: crate::online::PresencePoster::default(),
            friends_backend: settings.friends_backend,
            show_current_server: settings.show_current_server,
            master_volume: settings.master_volume,
            music_volume: settings.music_volume,
            jukebox_volume: settings.jukebox_volume,
            weather_volume: settings.weather_volume,
            blocks_volume: settings.blocks_volume,
            hostile_volume: settings.hostile_volume,
            friendly_volume: settings.friendly_volume,
            players_volume: settings.players_volume,
            ambient_volume: settings.ambient_volume,
            voice_volume: settings.voice_volume,
            ui_volume: settings.ui_volume,
            skin_cape: settings.skin_cape,
            skin_jacket: settings.skin_jacket,
            skin_left_sleeve: settings.skin_left_sleeve,
            skin_right_sleeve: settings.skin_right_sleeve,
            skin_left_pants: settings.skin_left_pants,
            skin_right_pants: settings.skin_right_pants,
            skin_hat: settings.skin_hat,
            skin_main_hand_right: settings.skin_main_hand_right,
            display_mode: DisplayMode::from_u8(settings.display_mode),
            cloud_mode: CloudMode::from_u8(settings.cloud_mode),
            // Eternal: the built-in shaders are gone; a saved one is off.
            shader_pack: settings
                .shader_pack
                .clone()
                .filter(|name| !matches!(name.as_str(), "Eternal Classic" | "Eternal Vivid")),
            shader_packs_dir: game_dir.join("shaderpacks"),
            attack_indicator: crate::ui::hud::AttackIndicatorMode::from_u8(
                settings.attack_indicator,
            ),
            slider_can_change_value: true,
            chat_options: settings.chat.sanitized(),
            controls: settings.controls.sanitized(),
            force_unicode_font: settings.force_unicode_font,
            japanese_glyph_variants: settings.japanese_glyph_variants,
            active_slider: None,
            video_tab: Default::default(),
            settings_dir: game_dir.to_path_buf(),
            settings_dirty: false,
            options_saved: false,
            bench_render_distance: Default::default(),
            splashes: Vec::new(),
            splash: None,
            menu_open_time: None,
            last_favicon_count: 0,
            favicon_dirty_since: None,
            active_packs: Vec::new(),
            available_packs: Vec::new(),
            resource_completion_revision: 0,
            asset_reload_revision: 0,
            packs_dir: game_dir.join("resourcepacks"),
            pack_toggle: None,
            rescan_packs: false,
            pack_scan: None,
            open_pack_folders: Default::default(),
            reload_assets: false,
            reload_fonts: false,
            pack_search: TextFieldState::new(MAX_SEARCH),
            modrinth_search: TextFieldState::new(MAX_SEARCH),
            modrinth: modrinth::ModrinthUi::default(),
            shader_settings: shader_settings::ShaderSettingsUi::default(),
            debug_search: TextFieldState::new(MAX_SEARCH),
            keybind_search: TextFieldState::new(MAX_SEARCH),
            shader_keys: Default::default(), // Eternal
            keybind_seen: String::new(),     // Eternal
            settings_search: options::video_settings::settings_search::Ui::new(), // Eternal
            renaming_profile: None,          // Eternal
            profile_name: TextFieldState::new(profiles::MAX_NAME), // Eternal
            world_server: Default::default(),
            java_args: TextFieldState::new(512),
            addon_search: TextFieldState::new(64),
        };
        // Saved on Bedrock but its files are gone: start on Default and pick
        // Bedrock again, which downloads them and then switches.
        if menu.theme == PanoramaTheme::Bedrock && !menu.bedrock_installed() {
            menu.theme = PanoramaTheme::Java;
            menu.pick_theme(PanoramaTheme::Bedrock);
        }
        menu
    }

    /// Chat Settings opened from chat; leaving them leaves the menu, back to
    /// the chat screen that opened them.
    pub fn open_chat_settings(&mut self, key_bindings: &KeyBindings) {
        self.settings_back = Screen::Main;
        self.set_screen(Screen::OptionsChatSettings, key_bindings);
    }

    pub fn binding_capture_active(&self) -> bool {
        matches!(self.screen, Screen::OptionsKeybinds) && self.action_binding.is_some()
    }

    pub fn end_binding_capture(&mut self) {
        self.action_binding = None;
    }

    /// Eternal: the open screen's name (`Main`, `Multiplayer`, `Options`...)
    /// for a test harness or agent.
    pub fn screen_name(&self) -> String {
        let debug = format!("{:?}", self.screen);
        debug
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .next()
            .unwrap_or_default()
            .to_owned()
    }

    fn set_screen(&mut self, screen: Screen, key_bindings: &KeyBindings) {
        self.field_clicked = false;
        self.tab_cycled_fields = false;
        // Eternal: Controls, Mouse Settings, Chat Settings, Accessibility
        // Settings and Plugins are tabs of Settings now; whatever opens one
        // opens Settings on its tab.
        // Eternal: Options is Settings now.
        let screen = match screen {
            Screen::Options => Screen::OptionsVideo,
            screen => screen,
        };
        let screen = match options::video_settings::VideoTab::merged(&screen) {
            Some(tab) => {
                if !matches!(self.screen, Screen::OptionsVideo) || self.video_tab != tab {
                    self.scroll_offset = 0.0;
                }
                self.video_tab = tab;
                Screen::OptionsVideo
            }
            None => screen,
        };
        self.screen_removed(self.is_options_screen(), key_bindings);
        // Vanilla opens Key Binds with a fresh list and returns to Controls's
        // own; neither should inherit the other's offset.
        if matches!(screen, Screen::OptionsKeybinds)
            || matches!(self.screen, Screen::OptionsKeybinds)
        {
            self.scroll_offset = 0.0;
        }
        // Eternal: each visit to Key Binds starts with an empty search.
        let to_keybinds = matches!(screen, Screen::OptionsKeybinds)
            && !matches!(self.screen, Screen::OptionsKeybinds);
        if to_keybinds {
            self.keybind_search.clear();
            // Eternal: Settings, Options or wherever opened it.
            self.keybinds_back = self.screen.clone_screen();
        }
        // Eternal: each visit to Multiplayer starts with an empty search; its
        // own forms (Add, Edit, Delete, Direct Connection) keep it.
        if matches!(screen, Screen::ServerList)
            && !matches!(
                self.screen,
                Screen::ServerList
                    | Screen::AddServer
                    | Screen::EditServer(_)
                    | Screen::ConfirmDelete(_)
                    | Screen::DirectConnect
            )
        {
            self.server_search.clear();
        }
        // Eternal: leaving Settings empties its search.
        if !matches!(screen, Screen::OptionsVideo) {
            self.settings_search.field.clear();
        }
        self.scrollbar_drag = None;
        self.glide.clear();
        self.screen = screen;
        self.end_binding_capture();
        self.focused_field = None;
        // Eternal: typing searches Key Binds at once, as vanilla's search
        // screens do.
        if to_keybinds {
            self.focused_field = Some(0);
        }
        self.focus = None;
        self.screen_gen += 1;
        self.slider_can_change_value = true;
        self.active_slider = None;
        self.focusable_count = 0;
        self.last_field_click = None;
        self.field_undo_stack.clear();
        // Favicons and friend faces share one GPU atlas; force a rebuild on
        // screen change so the correct set loads for the screen we're entering.
        self.last_favicon_count = usize::MAX;
        self.favicon_dirty_since = None;
        self.last_face_count = usize::MAX;
        self.face_dirty_since = None;
        self.world_icons_uploaded = false;
    }

    /// FOV-effect scale used by the camera: the stored slider fraction squared
    /// (vanilla `fovEffectScale` xmaps the slider position through
    /// `Mth::square`).
    pub fn fov_effect(&self) -> f32 {
        self.fov_effect_scale * self.fov_effect_scale
    }

    /// The player whose skin the title screen shows, `None` without a
    /// profile. Starts fetching their face for the Bedrock Profile button.
    pub fn set_player_face(&mut self, uuid: Option<&uuid::Uuid>) {
        self.player_face = uuid.map(|uuid| uuid.simple().to_string());
        if let Some(uuid) = &self.player_face {
            friends::fetch_face(&self.rt, uuid.clone(), &self.face_cache);
        }
    }

    /// The account the menu shows and joins with.
    pub fn set_account(
        &mut self,
        username: String,
        access_token: Option<String>,
        key_bindings: &KeyBindings,
    ) {
        self.username = username;
        self.access_token = access_token;
        if self.account_gated() {
            self.set_screen(Screen::Account, key_bindings);
        }
    }

    /// Sign-in is required and nobody is signed in yet.
    pub fn account_gated(&self) -> bool {
        self.account_required && self.access_token.is_none()
    }

    /// Puts the menu behind sign-in: with no account, it opens on the
    /// account screen and only Sign In or Quit leave it.
    pub fn require_account(&mut self, key_bindings: &KeyBindings) {
        self.account_required = true;
        if self.account_gated() {
            self.set_screen(Screen::Account, key_bindings);
        }
    }

    /// A form's text field has keyboard focus.
    pub fn text_field_focused(&self) -> bool {
        self.focused_field.is_some()
    }

    pub fn gui_scale(&self, screen_w: f32, screen_h: f32) -> f32 {
        eternal_render::renderer::gui::gui_scale(
            screen_w,
            screen_h,
            self.gui_scale_setting,
            self.force_unicode_font,
        )
    }

    pub fn font_options(&self) -> FontOptions {
        FontOptions {
            uniform: self.force_unicode_font,
            japanese_variants: self.japanese_glyph_variants,
        }
    }

    /// Per-category volumes for the audio engine, indexed by `SoundCategory`;
    /// the exhaustive match keeps a new category from compiling without a
    /// slider.
    pub fn category_volumes(&self) -> [f32; SoundCategory::COUNT] {
        let muted = MUTED.load(std::sync::atomic::Ordering::Relaxed);
        std::array::from_fn(|index| match SoundCategory::from_index(index as u8) {
            SoundCategory::Master if muted => 0.0,
            SoundCategory::Master => self.master_volume,
            SoundCategory::Music => self.music_volume,
            SoundCategory::Records => self.jukebox_volume,
            SoundCategory::Weather => self.weather_volume,
            SoundCategory::Blocks => self.blocks_volume,
            SoundCategory::Hostile => self.hostile_volume,
            SoundCategory::Neutral => self.friendly_volume,
            SoundCategory::Players => self.players_volume,
            SoundCategory::Ambient => self.ambient_volume,
            SoundCategory::Voice => self.voice_volume,
            SoundCategory::Ui => self.ui_volume,
        })
    }

    pub fn set_bench_render_distance(&mut self, rd: u32) {
        self.bench_render_distance
            .set(&mut self.render_distance, rd);
    }

    pub fn restore_bench_render_distance(&mut self) -> Option<u32> {
        self.bench_render_distance
            .restore(&mut self.render_distance)
    }

    /// Writes pending slider changes, vanilla `OptionsSubScreen.removed()`.
    /// Vanilla `Options.save`: writes the settings, then the game broadcasts
    /// the client information.
    pub fn save_options(&mut self, key_bindings: &KeyBindings) {
        self.flush_settings(key_bindings);
        self.options_saved = true;
    }

    /// The closing screen's `removed()`: an options screen saves
    /// ([`Self::save_options`]), any other writes what's pending.
    pub fn screen_removed(&mut self, options_screen: bool, key_bindings: &KeyBindings) {
        if options_screen {
            self.save_options(key_bindings);
        } else {
            self.flush_settings(key_bindings);
        }
    }

    /// Eternal: Zoom settings changed on the Zoom tab since the last call.
    pub fn take_zoom_settings(&mut self) -> Option<eternal_input::zoom::Settings> {
        self.zoom_settings_changed.take()
    }

    pub fn take_options_saved(&mut self) -> bool {
        std::mem::take(&mut self.options_saved)
    }

    pub fn flush_settings(&mut self, key_bindings: &KeyBindings) {
        if self.settings_dirty {
            self.save_settings(key_bindings);
        }
    }

    fn save_settings(&mut self, key_bindings: &KeyBindings) {
        // Eternal: on a server with per-server settings, the file keeps the
        // usual ones.
        let usual = self
            .active_preset
            .as_ref()
            .map(|active| active.before.clone());
        // A failed write stays dirty so the next screen change retries it.
        self.settings_dirty = save_settings(
            &self.settings_dir,
            &Settings {
                key_bindings: key_bindings.clone(),
                gui_scale: self.gui_scale_setting,
                render_distance: self
                    .bench_render_distance
                    .saved()
                    .or(usual.as_ref().map(|u| u.render_distance))
                    .unwrap_or(self.render_distance),
                chunk_detail: self.chunk_detail,
                distant_terrain: usual
                    .as_ref()
                    .map_or(self.distant_terrain, |u| u.distant_terrain),
                generate_distant_terrain: self.generate_distant_terrain,
                simulation_distance: self.simulation_distance,
                fov: self.fov,
                fov_effect_scale: self.fov_effect_scale,
                damage_tilt_strength: self.damage_tilt_strength,
                brightness: self.brightness,
                sensitivity: self.sensitivity,
                invert_mouse_x: self.invert_mouse_x,
                invert_mouse_y: self.invert_mouse_y,
                view_bobbing: self.view_bobbing,
                menu_background_blurriness: self.menu_background_blurriness,
                chunk_fade: self.chunk_fade,
                mipmap_levels: self.mipmap_levels,
                particles: self.particles,
                show_subtitles: self.show_subtitles,
                advanced_item_tooltips: self.advanced_item_tooltips,
                show_autosave_indicator: self.show_autosave_indicator,
                per_server_settings: self.per_server_settings,
                vignette: self.vignette,
                discord: self.discord.clone(),
                telemetry: self.telemetry.clone(),
                low_health_warning: self.low_health_warning,
                entity_shadows: self.entity_shadows,
                entity_culling: self.entity_culling,
                dynamic_lights: self.dynamic_lights,
                dynamic_light_entities: self.dynamic_light_entities,
                leaf_culling: self.leaf_culling,
                beam_culling: self.beam_culling,
                sign_text_culling: self.sign_text_culling,
                frame_culling: self.frame_culling,
                weather_culling: self.weather_culling,
                async_particles: self.async_particles,
                connected_textures: self.connected_textures,
                connected_glass: self.connected_glass,
                custom_animations: self.custom_animations,
                better_grass: self.better_grass,
                emissive_textures: self.emissive_textures,
                custom_entity_models: self.custom_entity_models,
                random_entity_textures: self.random_entity_textures,
                custom_item_textures: self.custom_item_textures,
                dev_tools: self.dev_tools,
                language: self.language.clone(),
                smooth_lighting: self.smooth_lighting,
                fast_leaves: self.fast_leaves,
                biome_blend: self.biome_blend,
                hotbar_height: self.hotbar_height,
                entity_distance: self.entity_distance,
                weather_radius: self.weather_radius,
                cloud_range: self.cloud_range,
                anisotropy: self.anisotropy,
                nightly_builds: self.nightly_builds,
                vsync: self.vsync,
                render_scale: self.render_scale,
                upscale_sharpening: self.upscale_sharpening,
                max_framerate: self.max_framerate,
                inactivity_fps_limit: self.inactivity_fps_limit,
                unfocused_fps: self.unfocused_fps,
                show_online_status: self.show_online_status,
                presence_sharing: self.presence_sharing,
                friends_backend: self.friends_backend,
                friends_eternal_default: true,
                show_current_server: self.show_current_server,
                master_volume: self.master_volume,
                music_volume: self.music_volume,
                jukebox_volume: self.jukebox_volume,
                weather_volume: self.weather_volume,
                blocks_volume: self.blocks_volume,
                hostile_volume: self.hostile_volume,
                friendly_volume: self.friendly_volume,
                players_volume: self.players_volume,
                ambient_volume: self.ambient_volume,
                voice_volume: self.voice_volume,
                ui_volume: self.ui_volume,
                skin_cape: self.skin_cape,
                skin_jacket: self.skin_jacket,
                skin_left_sleeve: self.skin_left_sleeve,
                skin_right_sleeve: self.skin_right_sleeve,
                skin_left_pants: self.skin_left_pants,
                skin_right_pants: self.skin_right_pants,
                skin_hat: self.skin_hat,
                skin_main_hand_right: self.skin_main_hand_right,
                cloud_mode: self.cloud_mode.to_u8(),
                shader_pack: match &usual {
                    Some(usual) => usual.shader_pack.clone(),
                    None => self.shader_pack.clone(),
                },
                attack_indicator: self.attack_indicator.to_u8(),
                display_mode: self.display_mode.to_u8(),
                theme: self.theme.to_u8(),
                chat: self.chat_options,
                controls: self.controls,
                force_unicode_font: self.force_unicode_font,
                japanese_glyph_variants: self.japanese_glyph_variants,
                last_server: self.last_mp_ip.clone(),
                resource_packs: self.saved_resource_packs.clone(), // Eternal
            },
        )
        .is_err();
    }

    pub fn set_display_mode(&mut self, display_mode: DisplayMode, key_bindings: &KeyBindings) {
        self.display_mode = display_mode;
        self.save_settings(key_bindings);
    }

    /// Where the open draggable list is scrolled: `top`, `end` or `middle`.
    #[cfg(feature = "test-harness")]
    pub fn list_scroll(&self) -> &'static str {
        if self.scroll_offset <= 0.0 {
            "top"
        } else if self.scroll_offset >= self.scroll_max {
            "end"
        } else {
            "middle"
        }
    }

    pub fn main_hand_right(&self) -> bool {
        self.skin_main_hand_right
    }

    pub fn skin_options(&self) -> SkinOptions {
        SkinOptions {
            cape: self.skin_cape,
            jacket: self.skin_jacket,
            left_sleeve: self.skin_left_sleeve,
            right_sleeve: self.skin_right_sleeve,
            left_pants: self.skin_left_pants,
            right_pants: self.skin_right_pants,
            hat: self.skin_hat,
            main_hand_right: self.skin_main_hand_right,
        }
    }

    fn current_server_preset(&self) -> crate::ui::server_presets::ServerPreset {
        crate::ui::server_presets::ServerPreset {
            shader_pack: self.shader_pack.clone(),
            render_distance: self.render_distance,
            distant_terrain: self.distant_terrain,
        }
    }

    fn apply_server_preset(&mut self, preset: &crate::ui::server_presets::ServerPreset) {
        // A pack since deleted stays as it is.
        if preset
            .shader_pack
            .as_ref()
            .is_none_or(|name| self.shader_packs_dir.join(name).exists())
        {
            self.shader_pack = preset.shader_pack.clone();
        }
        self.render_distance = preset.render_distance.clamp(2, self.render_distance_max());
        self.set_distant_terrain(preset.distant_terrain);
    }

    /// Eternal: joining a server: its remembered settings go on.
    pub fn begin_server_preset(&mut self, address: &str) {
        self.end_server_preset();
        if !self.per_server_settings {
            return;
        }
        let (active, apply) = self
            .server_presets
            .join(address, self.current_server_preset());
        if let Some(preset) = apply {
            tracing::info!("Using this server's own settings ({address})");
            self.apply_server_preset(&preset);
        }
        self.active_preset = Some(active);
    }

    /// Eternal: leaving a server: a change made there is remembered for it,
    /// and the usual settings come back.
    pub fn end_server_preset(&mut self) {
        let Some(active) = self.active_preset.take() else {
            return;
        };
        let current = self.current_server_preset();
        let usual = self.server_presets.leave(active, current);
        self.apply_server_preset(&usual);
    }

    /// Sets Distant Terrain to `chunks`, 0 for off, else snapped to the
    /// slider's steps, as a script asks.
    pub fn set_distant_terrain(&mut self, chunks: u32) {
        self.distant_terrain = distant_terrain_chunks(distant_terrain_step(chunks));
    }

    pub fn set_menu_background_blurriness(&mut self, radius: u8) {
        self.menu_background_blurriness = radius.min(MAX_MENU_BACKGROUND_BLURRINESS);
        self.settings_dirty = true;
    }

    fn set_chunk_fade(&mut self, twentieths: u8) {
        self.chunk_fade = twentieths.min(MAX_CHUNK_FADE);
        self.settings_dirty = true;
    }

    #[cfg(feature = "test-harness")]
    pub fn set_chunk_fade_secs(&mut self, secs: f32) {
        self.set_chunk_fade((secs * 1000.0 / chunk_fade_ms(1) as f32).round() as u8);
    }

    pub fn chunk_fade_ms(&self) -> u32 {
        chunk_fade_ms(self.chunk_fade)
    }

    /// F3+H: vanilla flips `advancedItemTooltips` and saves the options.
    pub fn toggle_advanced_item_tooltips(&mut self, key_bindings: &KeyBindings) -> bool {
        self.advanced_item_tooltips = !self.advanced_item_tooltips;
        self.settings_dirty = true;
        self.save_options(key_bindings);
        self.advanced_item_tooltips
    }

    pub fn set_main_hand_right(&mut self, right: bool, key_bindings: &KeyBindings) {
        self.skin_main_hand_right = right;
        self.save_settings(key_bindings);
    }

    /// Shows or hides `part`, as its Skin Customization toggle does.
    #[cfg(feature = "test-harness")]
    pub fn set_model_part(
        &mut self,
        part: eternal_models::entity_model::PlayerModelPart,
        shown: bool,
    ) {
        use eternal_models::entity_model::PlayerModelPart::*;
        *match part {
            Cape => &mut self.skin_cape,
            Jacket => &mut self.skin_jacket,
            LeftSleeve => &mut self.skin_left_sleeve,
            RightSleeve => &mut self.skin_right_sleeve,
            LeftPantsLeg => &mut self.skin_left_pants,
            RightPantsLeg => &mut self.skin_right_pants,
            Hat => &mut self.skin_hat,
        } = shown;
    }

    /// The builds this client updates to at its next start.
    pub fn update_channel(&self) -> Channel {
        if self.nightly_builds {
            Channel::Nightly
        } else {
            Channel::Stable
        }
    }

    pub fn open_options(&mut self, key_bindings: &KeyBindings) {
        // Stale after a disconnect; the in-game path re-sets it every frame.
        self.server_render_distance = 0;
        self.settings_back = Screen::Main;
        self.set_screen(Screen::OptionsVideo, key_bindings);
    }

    /// Open the friends screen and kick off a fetch (no-op without a token).
    fn open_friends(&mut self, key_bindings: &KeyBindings) {
        self.set_screen(Screen::Friends, key_bindings);
        self.scroll_offset = 0.0;
        self.friend_tab = FriendTab::Friends;
        self.add_friend_name.clear();
        self.friends_ui.reset(); // Eternal
        self.pending_remove = None;
        *self.action_error.write() = None;
        self.refresh_friends_now();
    }

    /// Eternal: the open screen's surface name for UI edits, as
    /// `screen.options_video`.
    pub fn surface_name(&self) -> String {
        let debug = format!("{:?}", self.screen);
        let name = debug.split(['(', ' ', '{']).next().unwrap_or("none");
        let mut snake = String::new();
        for (i, c) in name.chars().enumerate() {
            if c.is_ascii_uppercase() && i > 0 {
                snake.push('_');
            }
            snake.push(c.to_ascii_lowercase());
        }
        format!("screen.{snake}")
    }

    pub fn is_options_screen(&self) -> bool {
        matches!(
            self.screen,
            Screen::Options
                | Screen::OptionsOnline
                | Screen::OptionsVideo
                | Screen::OptionsSkinCustomization
                | Screen::OptionsMusicSounds
                | Screen::OptionsControls
                | Screen::OptionsMouse
                | Screen::OptionsKeybinds
                | Screen::OptionsFontSettings
                | Screen::OptionsLanguage
                | Screen::OptionsChatSettings
                | Screen::OptionsResourcePacks
                | Screen::ModrinthBrowse
                | Screen::ModrinthProject
                | Screen::ShaderSettings
                | Screen::OptionsAccessibility
                | Screen::OptionsCredits
                | Screen::OptionsPlugins
                | Screen::OptionsZoom
                | Screen::CreditsRoll
                | Screen::DebugOptions
                | Screen::Friends // Eternal: opened from the pause menu
                | Screen::Social // Eternal: opened by its key
        )
    }

    /// Eternal: whether the Plugins page shows, so the app keeps its list
    /// current.
    pub fn showing_plugins(&self) -> bool {
        matches!(self.screen, Screen::OptionsVideo)
            && self.video_tab == options::video_settings::VideoTab::Plugins
    }

    pub fn start_transition_open(&mut self) {
        if let Some(ref mut tr) = self.transition {
            tr.open_start = Some(Instant::now());
        }
    }

    pub fn is_main_screen(&self) -> bool {
        matches!(self.screen, Screen::Main)
    }

    pub fn theme(&self) -> PanoramaTheme {
        self.theme
    }

    pub fn commit_theme(&mut self, theme: PanoramaTheme, key_bindings: &KeyBindings) {
        self.theme = theme;
        self.save_settings(key_bindings);
    }

    /// The title screen's rotating 3D skin. Pomme's and Bedrock's screens
    /// have one; the vanilla title screen has no such thing.
    pub fn skin_preview(&self) -> Option<eternal_render::renderer::MenuSkin> {
        if !self.is_main_screen() {
            return None;
        }
        match self.theme {
            PanoramaTheme::Pomme => Some(eternal_render::renderer::MenuSkin {
                at: (0.7, 0.5),
                scale: 1.0,
            }),
            PanoramaTheme::Bedrock => self.bedrock_skin,
            PanoramaTheme::Java => None,
        }
    }

    /// `SplashManager.apply`: a reload swaps the list, not the line showing.
    pub fn load_splashes(&mut self, resources: &dyn ResourceManager) {
        self.splashes = splash::load(resources);
    }

    /// `TitleScreen.init`: a splash is picked only while there is none, so a
    /// fresh title screen clears it first.
    pub fn pick_splash(&mut self) {
        if self.splash.is_none() {
            let now = eternal_world::local_time::now();
            self.splash = splash::pick(
                &self.splashes,
                &self.username,
                now.month() as u32,
                u32::from(now.day()),
            );
        }
    }

    fn is_server_list_screen(&self) -> bool {
        matches!(self.screen, Screen::ServerList)
    }

    fn is_friends_screen(&self) -> bool {
        matches!(self.screen, Screen::Friends)
    }

    /// The favicons and faces the current screen draws, once either changed
    /// (`set_screen` marks both changed).
    pub fn menu_atlas_images(&mut self) -> Option<Vec<(String, Vec<u8>, u32)>> {
        let bedrock_main = self.is_main_screen() && self.theme == PanoramaTheme::Bedrock;
        // Eternal: the Modrinth screens' own pictures.
        if matches!(
            self.screen,
            Screen::ModrinthBrowse | Screen::ModrinthProject
        ) {
            return self.modrinth_atlas_images();
        }
        // Eternal: the world list's icons.
        if matches!(self.screen, Screen::WorldList) {
            return self.world_icon_images();
        }
        let favicons = bedrock_main || self.is_server_list_screen();
        let faces = bedrock_main || self.is_friends_screen();
        let favicons_changed = favicons && self.favicons_changed();
        let faces_changed = faces && self.faces_changed();
        if !favicons_changed && !faces_changed {
            return None;
        }
        let mut images = Vec::new();
        if favicons {
            images.extend(self.collect_favicons());
        }
        if faces {
            images.extend(self.collect_faces());
        }
        (!images.is_empty()).then_some(images)
    }

    fn favicons_changed(&mut self) -> bool {
        let count = self
            .ping_results
            .read()
            .values()
            .filter(|s| {
                matches!(
                    s,
                    PingState::Success {
                        favicon_rgba: Some(_),
                        ..
                    }
                )
            })
            .count();
        atlas_dirty(
            count,
            &mut self.last_favicon_count,
            &mut self.favicon_dirty_since,
        )
    }

    fn collect_favicons(&self) -> Vec<(String, Vec<u8>, u32)> {
        let results = self.ping_results.read();
        results
            .iter()
            .filter_map(|(addr, state)| {
                if let PingState::Success {
                    favicon_rgba: Some(rgba),
                    ..
                } = state
                {
                    let size = (rgba.len() as f32 / 4.0).sqrt() as u32;
                    Some((addr.clone(), rgba.clone(), size))
                } else {
                    None
                }
            })
            .collect()
    }

    fn faces_changed(&mut self) -> bool {
        let count = self.face_cache.read().len();
        atlas_dirty(count, &mut self.last_face_count, &mut self.face_dirty_since)
    }

    fn collect_faces(&self) -> Vec<(String, Vec<u8>, u32)> {
        self.face_cache
            .read()
            .iter()
            .map(|(uuid, rgba)| (uuid.clone(), rgba.clone(), 8))
            .collect()
    }

    /// The screen a player's own disconnect leaves them on: the title screen
    /// `to_title`, else the server list.
    pub fn show_after_disconnect(&mut self, to_title: bool, key_bindings: &KeyBindings) {
        let screen = if to_title {
            Screen::Main
        } else {
            Screen::ServerList
        };
        self.set_screen(screen, key_bindings);
    }

    pub fn show_disconnect(&mut self, disconnection: Disconnection, key_bindings: &KeyBindings) {
        // Eternal: losing a multiplayer connection counts down to
        // reconnecting; one that never got in (a wrong address, a server
        // that's down) only offers Reconnect.
        if disconnection.back == DisconnectBack::ServerList {
            if disconnection.title == LOST_TITLE {
                self.reconnect.disconnected(std::time::Instant::now());
            } else {
                self.reconnect.cancel();
            }
        }
        self.set_screen(Screen::Disconnected(disconnection), key_bindings);
    }

    /// Eternal: a join starts, which Reconnect makes again.
    pub fn remember_join(
        &mut self,
        server: &crate::ui::server_list::JoinedServer,
        username: &str,
        protocol: Option<i32>,
    ) {
        self.reconnect.remember(server, username, protocol);
    }

    /// Resolves a world for launch, since the world list and the saves
    /// directory are private to the menu.
    pub fn world_to_launch(
        &mut self,
        folder: &str,
    ) -> Option<(crate::ui::world_list::WorldSummary, PathBuf)> {
        let world = self.world_list.get_or_load(folder)?.clone();
        Some((world, self.saves_dir.join(folder)))
    }

    /// Marks a world as played once its server has opened, so a failed launch
    /// leaves the list order alone.
    pub fn world_played(&mut self, folder: &str) {
        if let Err(error) = self.world_list.touch_last_played(folder) {
            tracing::warn!("Failed to record the last played time for {folder}: {error}");
        }
    }

    /// Advance the button focus ring on Tab / Shift+Tab. Wrapping uses last
    /// frame's widget count, since this frame's isn't known until the immediate
    /// mode build finishes; the count is stable frame-to-frame.
    fn focus_advance(&mut self, input: &MenuInput) {
        if !input.tab {
            return;
        }
        // Eternal: Tab onto a button takes the keyboard from a text field,
        // as vanilla's single focus does, unless Tab just moved the field.
        if !std::mem::take(&mut self.tab_cycled_fields) && self.focused_field.is_some() {
            self.unfocus_current_field();
            self.focused_field = None;
        }
        let n = self.focusable_count;
        self.focus = (n != 0).then(|| helpers::step_ring(self.focus, n, input.shift));
        // `setFocused` from a Tab arms keyboard editing on a slider.
        self.slider_can_change_value = true;
    }

    fn make_focus_ctx(&self, input: &MenuInput) -> FocusCtx {
        FocusCtx {
            next_index: 0,
            focus: self.focus,
            clicked: input.clicked,
            screen_gen: self.screen_gen,
            activate: input.activate(),
            fired: false,
            clicked_focus: false,
            field_at_start: self.focused_field,
        }
    }

    /// Takes back the frame's focus and widget count, dropping a stale index;
    /// a frame that switched screens leaves the new screen's reset alone.
    fn finish_focus(&mut self, ctx: &FocusCtx) {
        if ctx.screen_gen != self.screen_gen {
            return;
        }
        self.focus = ctx.focus;
        self.focusable_count = ctx.next_index;
        // Eternal: one focus, as in vanilla: a clicked text field takes it
        // from the buttons, and a clicked button from an untouched field.
        if std::mem::take(&mut self.field_clicked) {
            self.focus = None;
        } else if ctx.clicked_focus && self.focused_field == ctx.field_at_start {
            self.unfocus_current_field();
            self.focused_field = None;
        }
        if self.focus.is_some_and(|f| f >= ctx.next_index) {
            self.focus = None;
        }
    }

    /// Eternal: [`Self::build_screen`], faded in for a moment after the
    /// screen opens (`ui::anim`).
    pub fn build(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        key_bindings: &mut KeyBindings,
        text_width_fn: impl Fn(&str, f32) -> f32,
    ) -> MainMenuResult {
        if self.opened.0 != self.screen_gen {
            self.opened = (self.screen_gen, std::time::Instant::now());
        }
        let mut result = self.build_screen(screen_w, screen_h, input, key_bindings, text_width_fn);
        let alpha = crate::ui::anim::open_alpha(self.opened.1);
        if alpha < 1.0 {
            crate::ui::anim::fade(&mut result.elements, alpha, (screen_w, screen_h));
        }
        result
    }

    fn build_screen(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        key_bindings: &mut KeyBindings,
        text_width_fn: impl Fn(&str, f32) -> f32,
    ) -> MainMenuResult {
        match self.screen {
            Screen::Main => {
                self.preping_servers();
                let mut result =
                    self.build_main(screen_w, screen_h, input, text_width_fn, key_bindings);
                if let Some(action) =
                    self.drive_theme_transition(&mut result.elements, screen_w, screen_h)
                {
                    result.action = action;
                }
                result
            }

            Screen::ServerList => {
                self.build_server_list(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::WorldList => {
                self.build_world_list(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::CreateWorld => {
                self.build_create_world(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::EditWorld(_) => {
                self.build_edit_world(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::WorldServer(_) => {
                self.build_world_server(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::WorldAddons => {
                self.build_world_addons(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::WorldConfigs => {
                self.build_world_configs(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::ConfirmDeleteWorld(_) => self.build_confirm_delete_world(
                screen_w,
                screen_h,
                input,
                &text_width_fn,
                key_bindings,
            ),
            Screen::Friends => {
                self.build_friends(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::Social => {
                self.build_social(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::Account => self.build_account(screen_w, screen_h, input, key_bindings),
            Screen::ConfirmDelete(_) => {
                self.build_confirm_delete(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::DirectConnect => {
                self.build_direct_connect(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::AddServer | Screen::EditServer(_) => {
                self.build_edit_server(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::Disconnected(_) => {
                self.build_disconnected(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::Options => {
                self.build_video_settings(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsOnline => {
                self.build_options_online(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            // Eternal: Sodium-style, with Pomme Settings' pages as tabs.
            Screen::OptionsVideo => {
                self.build_video_settings(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsSkinCustomization => {
                self.build_options_skin(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsMusicSounds => {
                self.build_options_music(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsControls => {
                self.build_options_controls(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsMouse => {
                self.build_options_mouse(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsKeybinds => {
                self.build_options_keybinds(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsFontSettings => {
                self.build_options_font(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsLanguage => {
                self.build_language(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::Crashed(..) => {
                self.build_crashed(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::TelemetryConsent => self.build_telemetry_consent(
                screen_w,
                screen_h,
                input,
                &text_width_fn,
                key_bindings,
            ),
            Screen::OptionsChatSettings => {
                self.build_options_chat(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsResourcePacks => self.build_options_resource_packs(
                screen_w,
                screen_h,
                input,
                &text_width_fn,
                key_bindings,
            ),
            // Eternal: the Modrinth browser.
            Screen::ModrinthBrowse => {
                self.build_modrinth_browse(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::ModrinthProject => {
                self.build_modrinth_project(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            // Eternal: the shader pack's settings.
            Screen::ShaderSettings => {
                self.build_shader_settings(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsAccessibility => self.build_options_accessibility(
                screen_w,
                screen_h,
                input,
                &text_width_fn,
                key_bindings,
            ),
            Screen::OptionsCredits => {
                self.build_options_credits(screen_w, screen_h, input, key_bindings)
            }
            // Eternal: tabs of Settings, which `set_screen` opens instead.
            Screen::OptionsPlugins | Screen::OptionsZoom => {
                self.build_video_settings(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::CreditsRoll => {
                self.build_credits_roll(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::DebugOptions => {
                self.build_debug_options(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
        }
    }

    /// Eternal: pings the first servers in the list a second after the
    /// title screen appears, so Multiplayer opens with their status already
    /// in. Not at boot (startup stays as it was), and only once a launch.
    fn preping_servers(&mut self) {
        const SERVERS: usize = 12;
        let Some(after) = self.preping_after else {
            return;
        };
        if after.elapsed() < std::time::Duration::from_secs(1) {
            return;
        }
        self.preping_after = None;
        let pinged = self.ping_results.read();
        let to_ping: Vec<_> = self
            .server_list
            .servers
            .iter()
            .filter(|server| !pinged.contains_key(&server.address))
            .take(SERVERS)
            .cloned()
            .collect();
        drop(pinged);
        if !to_ping.is_empty() {
            ping_all_servers(
                &self.rt,
                &to_ping,
                &self.ping_results,
                &self.ping_generation,
            );
        }
    }

    fn refresh_servers(&self) {
        // Bump first so pings still in flight discard their stale results, then
        // clear so visible rows re-ping on the next draw (matches vanilla
        // refresh).
        self.ping_generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.ping_results.write().clear();
    }
}

#[cfg(feature = "test-harness")]
impl MainMenu {
    /// The open screen's name, as the `screen` expect checks it.
    pub fn harness_screen(&self) -> &'static str {
        match self.screen {
            Screen::Main => "title",
            Screen::ServerList => "server_list",
            Screen::DirectConnect => "direct_connect",
            Screen::WorldList => "world_list",
            Screen::CreateWorld => "create_world",
            Screen::Social => "social",   // Eternal
            Screen::Friends => "friends", // Eternal
            _ => "other",
        }
    }

    pub fn harness_address(&self) -> &str {
        self.edit_address.value()
    }
}

/// A menu over the game folder `dir`. A bare name gets a fresh, empty
/// temporary folder, so settings and the server list start at their
/// defaults; an absolute path (a test that restarts the menu over it) is
/// used as given.
/// Eternal: a bare name was a folder under the working directory, which a
/// settings save created in the repo root and the next run read back.
#[cfg(test)]
fn test_menu(dir: &str, key_bindings: &mut KeyBindings) -> MainMenu {
    let rt = std::sync::Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("current-thread runtime"),
    );
    let dir = if std::path::Path::new(dir).is_absolute() {
        std::path::PathBuf::from(dir)
    } else {
        tempfile::Builder::new()
            .prefix(dir)
            .tempdir()
            .expect("temporary game folder")
            .keep()
    };
    let mut menu = MainMenu::new(
        &dir,
        dir.join("bedrock"),
        rt,
        "tester".into(),
        "26.2".into(),
        None,
        key_bindings,
    );
    menu.gui_scale_setting = 1;
    menu
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bad_setting_keeps_the_rest() {
        let dir = std::env::temp_dir().join(format!("eternal-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("options.json");
        let text = r#"{"render_distance": 17, "fov": "very wide", "gui_scale": 3}"#;
        let settings = parse_settings(text, &path);
        assert_eq!(settings.render_distance, 17);
        assert_eq!(settings.gui_scale, 3);
        assert_eq!(settings.fov, Settings::default().fov);
        assert_eq!(
            std::fs::read_to_string(dir.join("options.json.unreadable")).unwrap(),
            text
        );
        // Not JSON at all: the defaults.
        assert_eq!(
            parse_settings("{\"render_dis", &path).render_distance,
            Settings::default().render_distance
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Eternal: how long building each main screen takes, for
    /// `cargo test -p eternal-client-core --lib menu_build_time -- --ignored
    /// --nocapture` (the dev profile is optimized).
    #[test]
    #[ignore]
    fn menu_build_time() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("/nonexistent-eternal-bench", &mut key_bindings);
        let width = |text: &str, scale: f32| text.len() as f32 * scale * 6.0;
        for (name, screen) in [
            ("title", Screen::Main),
            ("settings", Screen::OptionsVideo),
            ("pause", Screen::Options),
        ] {
            menu.screen = screen;
            let input = MenuInput::default();
            for _ in 0..50 {
                menu.build(2560.0, 1440.0, &input, &mut key_bindings, width);
            }
            let runs = 500;
            let start = std::time::Instant::now();
            let mut count = 0;
            for _ in 0..runs {
                count += menu
                    .build(2560.0, 1440.0, &input, &mut key_bindings, width)
                    .elements
                    .len();
            }
            let each = start.elapsed().as_secs_f64() * 1e6 / runs as f64;
            println!("BUILD {name}: {each:.1} us, {} elements", count / runs);
        }
    }

    #[test]
    fn the_theme_list_takes_the_clicks_over_the_buttons_beneath_it() {
        let mut key_bindings = KeyBindings::default();
        let width = |text: &str, scale: f32| text.len() as f32 * scale * 0.75;
        for theme in [
            PanoramaTheme::Java,
            PanoramaTheme::Pomme,
            PanoramaTheme::Bedrock,
        ] {
            let open_menu = |key_bindings: &mut KeyBindings| {
                let mut menu = test_menu("pomme-theme-list-click-test", key_bindings);
                menu.theme = theme;
                menu.toggle_theme();
                menu.build(854.0, 480.0, &MenuInput::default(), key_bindings, width);
                menu
            };
            let [x, y, w, h] = open_menu(&mut key_bindings)
                .dropdown_rect
                .expect("the open list is drawn");
            for (i, j) in (1..10).flat_map(|i| (1..10).map(move |j| (i, j))) {
                let mut menu = open_menu(&mut key_bindings);
                let click = MenuInput {
                    cursor: (x + w * i as f32 / 10.0, y + h * j as f32 / 10.0),
                    clicked: true,
                    ..Default::default()
                };
                let result = menu.build(854.0, 480.0, &click, &mut key_bindings, width);
                assert!(
                    !matches!(result.action, MenuAction::Quit)
                        && matches!(menu.screen, Screen::Main),
                    "{theme:?}: a click at ({i}, {j}) in the list reached a button beneath",
                );
            }
        }
    }

    #[test]
    fn advanced_tooltips_survive_a_restart() {
        let dir =
            std::env::temp_dir().join(format!("pomme-advanced-tooltips-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu(dir.to_str().unwrap(), &mut key_bindings);
        assert!(!menu.advanced_item_tooltips);
        assert!(menu.toggle_advanced_item_tooltips(&key_bindings));
        let menu = test_menu(dir.to_str().unwrap(), &mut key_bindings);
        assert!(menu.advanced_item_tooltips);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn options_save_as_their_screen_closes() {
        let dir = std::env::temp_dir().join(format!("pomme-options-save-{}", std::process::id()));
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu(dir.to_str().unwrap(), &mut key_bindings);
        menu.open_options(&key_bindings);
        menu.set_screen(Screen::OptionsSkinCustomization, &key_bindings);
        assert!(menu.take_options_saved(), "leaving Options saves");
        menu.set_main_hand_right(false, &key_bindings);
        assert!(!menu.take_options_saved(), "a change alone doesn't");
        menu.set_screen(Screen::Options, &key_bindings);
        assert!(menu.take_options_saved());
        assert!(!menu.take_options_saved());
        menu.screen_removed(true, &key_bindings);
        assert!(menu.take_options_saved(), "a replaced options screen saves");
        menu.screen_removed(false, &key_bindings);
        assert!(!menu.take_options_saved());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_bedrock_title_screen_uploads_faces_and_favicons_together() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-menu-atlas-test", &mut key_bindings);
        menu.theme = PanoramaTheme::Bedrock;
        menu.face_cache
            .write()
            .insert("face".into(), vec![0; 8 * 8 * 4]);
        menu.ping_results.write().insert(
            "server".into(),
            PingState::Success {
                motd: Vec::new(),
                players: Some((0, 0)),
                latency_ms: 0,
                version: String::new(),
                protocol: 0,
                compat: Compat::Native,
                favicon_rgba: Some(vec![0; 64 * 64 * 4]),
                player_names: Vec::new(),
            },
        );
        // A change uploads once it has held for the debounce.
        let settled = |menu: &mut MainMenu| {
            assert!(menu.menu_atlas_images().is_none());
            let pending = [&mut menu.favicon_dirty_since, &mut menu.face_dirty_since];
            for at in pending.into_iter().flatten() {
                *at -= std::time::Duration::from_secs(1);
            }
            menu.menu_atlas_images().map(|images| {
                let mut keys: Vec<_> = images.into_iter().map(|(key, ..)| key).collect();
                keys.sort();
                keys
            })
        };
        let both = Some(vec!["face".to_owned(), "server".to_owned()]);
        assert_eq!(settled(&mut menu), both);
        assert!(menu.menu_atlas_images().is_none());
        menu.set_screen(Screen::Friends, &key_bindings);
        assert_eq!(settled(&mut menu), Some(vec!["face".to_owned()]));
        menu.set_screen(Screen::Main, &key_bindings);
        assert_eq!(settled(&mut menu), both);
    }

    #[test]
    fn distant_terrain_snaps_to_its_slider_steps() {
        assert_eq!(distant_terrain_step(0), 0);
        assert_eq!(distant_terrain_chunks(distant_terrain_step(8)), 32);
        assert_eq!(distant_terrain_chunks(distant_terrain_step(100)), 96);
        assert_eq!(distant_terrain_chunks(distant_terrain_step(1000)), 256);
        for step in 0..=DISTANT_TERRAIN_STEPS {
            assert_eq!(distant_terrain_step(distant_terrain_chunks(step)), step);
        }
    }

    #[test]
    fn saves_from_before_eternal_friends_move_to_it_once() {
        let old = |backend: &str| {
            let mut json = serde_json::to_value(Settings::default()).unwrap();
            let fields = json.as_object_mut().unwrap();
            fields.remove("friends_eternal_default");
            fields.insert("friends_backend".into(), backend.into());
            let mut settings: Settings = serde_json::from_value(json).unwrap();
            move_to_eternal_friends(&mut settings);
            settings
        };
        let moved = old("mojang");
        assert_eq!(
            moved.friends_backend,
            crate::friends::FriendsBackend::Eternal
        );
        assert!(moved.friends_eternal_default);
        assert_eq!(
            old("disabled").friends_backend,
            crate::friends::FriendsBackend::Disabled
        );
        // Chosen again after the move, Microsoft's stays.
        let mut chosen = moved;
        chosen.friends_backend = crate::friends::FriendsBackend::Mojang;
        move_to_eternal_friends(&mut chosen);
        assert_eq!(
            chosen.friends_backend,
            crate::friends::FriendsBackend::Mojang
        );
    }

    #[test]
    fn saves_from_before_chunk_detail_off_load_as_off() {
        let mut json = serde_json::to_value(Settings::default()).unwrap();
        let fields = json.as_object_mut().unwrap();
        fields.remove("chunk_detail_v2");
        fields.insert("chunk_detail".into(), 8.into());
        let settings: Settings = serde_json::from_value(json).unwrap();
        assert_eq!(settings.chunk_detail, CHUNK_DETAIL_OFF);
    }

    #[test]
    fn a_chunk_bench_saves_the_players_render_distance_and_reads_their_chunk_detail() {
        let dir = std::env::temp_dir().join(format!("pomme-bench-rd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu(dir.to_str().unwrap(), &mut key_bindings);
        menu.render_distance = 12;
        menu.set_bench_render_distance(2);
        menu.chunk_detail = 4;
        menu.save_settings(&key_bindings);
        let saved = load_settings(&dir).render_distance;
        let chunk_detail = saved_chunk_detail(&dir);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(saved, 12);
        assert_eq!(menu.render_distance, 2);
        assert_eq!(chunk_detail, 4);
    }

    #[test]
    fn menu_background_blur_defaults_to_five_and_clamps_to_ten() {
        let mut legacy = serde_json::to_value(Settings::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("menu_background_blurriness");
        let legacy: Settings = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.menu_background_blurriness, 5);

        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("menu-blur-clamp", &mut key_bindings);
        menu.set_menu_background_blurriness(42);
        assert_eq!(
            menu.menu_background_blurriness,
            MAX_MENU_BACKGROUND_BLURRINESS
        );
    }

    #[test]
    fn chunk_fade_defaults_to_three_quarters_of_a_second_and_clamps_to_two() {
        let mut legacy = serde_json::to_value(Settings::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("chunk_fade");
        let legacy: Settings = serde_json::from_value(legacy).unwrap();
        assert_eq!(chunk_fade_ms(legacy.chunk_fade), 750);

        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("chunk-fade-clamp", &mut key_bindings);
        menu.set_chunk_fade(42);
        assert_eq!(menu.chunk_fade_ms(), 2000);
    }

    #[test]
    fn damage_tilt_defaults_to_full_strength_and_clamps_to_unit_range() {
        let mut legacy = serde_json::to_value(Settings::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("damage_tilt_strength");
        let legacy: Settings = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            legacy.damage_tilt_strength, 1.0,
            "legacy settings should default Damage Tilt to vanilla's 100%"
        );

        for (stored, expected) in [(-0.25, 0.0), (0.35, 0.35), (1.25, 1.0)] {
            assert_eq!(
                unit_range(stored),
                expected,
                "stored slider value {stored} should clamp to {expected}"
            );
        }
    }

    #[test]
    fn partial_chat_settings_keep_the_rest() {
        let mut json = serde_json::to_value(Settings {
            fov: 90,
            ..Settings::default()
        })
        .unwrap();
        json["chat"] = serde_json::json!({ "opacity": 0.3 });
        let loaded: Settings = serde_json::from_value(json).unwrap();
        assert_eq!(loaded.fov, 90);
        assert_eq!(
            loaded.chat,
            ChatOptions {
                opacity: 0.3,
                ..ChatOptions::default()
            }
        );
    }

    #[test]
    fn chat_settings_sanitize_like_option_instance_set() {
        let default = ChatOptions::default();
        assert_eq!(default.sanitized(), default);
        let invalid = ChatOptions {
            opacity: 1.5,
            scale: -0.1,
            width: f32::NAN,
            delay_secs: 7.0,
            ..default
        };
        assert_eq!(invalid.sanitized(), default);
        for (stored, expected) in [(0.55, 0.5), (6.0, 6.0), (-0.05, 0.0), (-1.0, 0.0)] {
            let chat = ChatOptions {
                delay_secs: stored,
                ..default
            };
            assert_eq!(chat.sanitized().delay_secs, expected, "delay {stored}");
        }
        for tenths in 0..=60 {
            let secs = tenths as f32 / 10.0;
            let chat = ChatOptions {
                delay_secs: secs,
                ..default
            };
            assert_eq!(chat.sanitized().delay_secs, secs, "delay {secs}");
        }
    }

    #[test]
    fn mouse_settings_round_trip() {
        let settings = Settings {
            invert_mouse_x: true,
            invert_mouse_y: true,
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let loaded: Settings = serde_json::from_str(&json).unwrap();
        assert!(loaded.invert_mouse_x);
        assert!(loaded.invert_mouse_y);
    }

    #[test]
    fn inactivity_fps_limit_defaults_to_afk_and_round_trips() {
        let mut legacy = serde_json::to_value(Settings::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("inactivity_fps_limit");
        let loaded: Settings = serde_json::from_value(legacy).unwrap();
        assert_eq!(loaded.inactivity_fps_limit, InactivityFpsLimit::Afk);

        let settings = Settings {
            inactivity_fps_limit: InactivityFpsLimit::Afk.cycle(),
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains(r#""inactivity_fps_limit":"minimized""#));
        let loaded: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.inactivity_fps_limit, InactivityFpsLimit::Minimized);
    }

    #[test]
    fn unfocused_fps_defaults_to_off_and_is_saved() {
        let mut legacy = serde_json::to_value(Settings::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("unfocused_fps");
        let loaded: Settings = serde_json::from_value(legacy).unwrap();
        assert_eq!(loaded.unfocused_fps, UnfocusedFps::Off);

        let settings = Settings {
            unfocused_fps: UnfocusedFps::Off.cycle(),
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains(r#""unfocused_fps":"15""#));
        let loaded: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.unfocused_fps, UnfocusedFps::Fps15);
    }

    #[test]
    fn font_variant_settings_round_trip() {
        let settings = Settings {
            force_unicode_font: true,
            japanese_glyph_variants: false,
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let loaded: Settings = serde_json::from_str(&json).unwrap();
        assert!(loaded.force_unicode_font);
        assert!(!loaded.japanese_glyph_variants);
    }

    #[test]
    fn display_mode_settings_are_backward_compatible_and_round_trip() {
        let mut legacy = serde_json::to_value(Settings::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("display_mode");
        let legacy: Settings = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.display_mode, 0);

        for mode in [
            DisplayMode::Windowed,
            DisplayMode::Borderless,
            DisplayMode::Fullscreen,
        ] {
            let settings = Settings {
                display_mode: mode.to_u8(),
                ..Settings::default()
            };
            let json = serde_json::to_string(&settings).unwrap();
            let loaded: Settings = serde_json::from_str(&json).unwrap();
            assert_eq!(DisplayMode::from_u8(loaded.display_mode), mode);
        }
    }

    #[test]
    fn theme_settings_are_backward_compatible_and_round_trip() {
        let mut legacy = serde_json::to_value(Settings::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("theme");
        let legacy: Settings = serde_json::from_value(legacy).unwrap();
        assert_eq!(PanoramaTheme::from_u8(legacy.theme), PanoramaTheme::Pomme);

        for theme in [
            PanoramaTheme::Pomme,
            PanoramaTheme::Java,
            PanoramaTheme::Bedrock,
        ] {
            let settings = Settings {
                theme: theme.to_u8(),
                ..Settings::default()
            };
            let json = serde_json::to_string(&settings).unwrap();
            let loaded: Settings = serde_json::from_str(&json).unwrap();
            assert_eq!(PanoramaTheme::from_u8(loaded.theme), theme);
        }
    }
}
