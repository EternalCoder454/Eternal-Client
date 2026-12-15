//! Eternal: Video Settings, laid out as Sodium's options screen: tabs across
//! the top (General, Quality, Performance, Shaders and Updates; the last
//! three were Pomme Settings' pages), each option a dark row with its name
//! on the left and its value on the right, grouped in blocks, and the
//! hovered option's description and performance impact in a panel beside
//! them. Every row drives the handlers the vanilla-style grid did
//! (`apply_option_click`, `apply_slider`), so what each changes and saves
//! is as it was.

use super::*;

mod settings_tabs;
// Eternal: the Voice Chat tab.
mod voice_tab;
// Eternal: the search over every settings screen, on Options.
pub(in crate::ui::menu) mod settings_search;

/// Video Settings' tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum VideoTab {
    #[default]
    General,
    Quality,
    Performance,
    Shaders,
    Updates,
    /// Eternal: settings profiles (`ui/menu/profiles.rs`).
    Profiles,
    /// Eternal: Controls and Mouse Settings, Chat Settings, Accessibility
    /// Settings and Plugins, once screens of their own
    /// ([`settings_tabs`]).
    Controls,
    Chat,
    Accessibility,
    Plugins,
    /// Eternal: proximity voice chat (`crate::voice`).
    Voice,
}

impl VideoTab {
    fn all() -> &'static [VideoTab] {
        // Phones and tablets don't update themselves (`update::enabled`).
        if cfg!(mobile) {
            &[
                Self::General,
                Self::Quality,
                Self::Performance,
                Self::Shaders,
                Self::Controls,
                Self::Chat,
                Self::Accessibility,
                Self::Plugins,
                Self::Voice,
                Self::Profiles,
            ]
        } else {
            &[
                Self::General,
                Self::Quality,
                Self::Performance,
                Self::Shaders,
                Self::Controls,
                Self::Chat,
                Self::Accessibility,
                Self::Plugins,
                Self::Voice,
                Self::Profiles,
                Self::Updates,
            ]
        }
    }

    /// Eternal: the tab a screen merged into Settings became.
    pub(crate) fn merged(screen: &Screen) -> Option<Self> {
        Some(match screen {
            Screen::OptionsControls | Screen::OptionsMouse => Self::Controls,
            Screen::OptionsChatSettings => Self::Chat,
            Screen::OptionsAccessibility => Self::Accessibility,
            Screen::OptionsPlugins | Screen::OptionsZoom => Self::Plugins,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Quality => "Quality",
            Self::Performance => "Performance",
            Self::Shaders => "Shaders",
            Self::Updates => "Updates",
            Self::Profiles => "Profiles",
            Self::Controls => "Controls",
            Self::Chat => "Chat",
            Self::Accessibility => "Accessibility",
            Self::Plugins => "Plugins",
            Self::Voice => "Voice Chat",
        }
    }
}

enum Control {
    /// A click cycles or flips it (`apply_option_click`).
    Button,
    /// Dragged along its track (`apply_slider` under `prefix`).
    Slider { prefix: &'static str, value: f32 },
    /// Eternal: a group's heading, drawn over it and not clickable.
    Header,
}

/// One option row.
struct Opt {
    /// The whole `Name: Value` label, as the click handler and the test
    /// harness know the option.
    label: String,
    control: Control,
    enabled: bool,
    description: String,
    impact: Option<&'static str>,
}

fn button(label: impl Into<String>, description: impl Into<String>, impact: &'static str) -> Opt {
    Opt {
        label: label.into(),
        control: Control::Button,
        enabled: true,
        description: description.into(),
        impact: Some(impact),
    }
}

fn slider(
    prefix: &'static str,
    label: impl Into<String>,
    value: f32,
    description: impl Into<String>,
    impact: &'static str,
) -> Opt {
    Opt {
        label: label.into(),
        control: Control::Slider { prefix, value },
        enabled: true,
        description: description.into(),
        impact: Some(impact),
    }
}

/// A label's name and its value, as Sodium shows them: no colon, and
/// `On`/`Off` for vanilla's `ON`/`OFF`.
fn split_label(label: &str) -> (&str, String) {
    let Some((name, value)) = label.split_once(": ") else {
        return (label, String::new());
    };
    let value = match value {
        "ON" => "On".to_owned(),
        "OFF" => "Off".to_owned(),
        value => value.to_owned(),
    };
    (name, value)
}

/// Biome Blend's value, vanilla's `NxN`.
fn biome_blend_label(radius: u8) -> String {
    if radius == 0 {
        format!("{BIOME_BLEND} Off")
    } else {
        let side = radius * 2 + 1;
        format!("{BIOME_BLEND} {side}x{side}")
    }
}

/// Cloud Range as it applies, up to what the far plane allows.
fn cloud_range_chunks(range: u16) -> i32 {
    i32::from(range).clamp(2, crate::renderer::view_options::max_cloud_range())
}

/// Anisotropic Filtering's value.
fn anisotropy_name(samples: u8) -> String {
    if samples <= 1 {
        "Off".to_owned()
    } else {
        format!("{samples}x")
    }
}

/// Greedy word wrap of `text` to `width`.
fn wrap(text: &str, width: f32, text_width: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && text_width(&candidate) > width {
                lines.push(std::mem::replace(&mut line, word.to_owned()));
            } else {
                line = candidate;
            }
        }
        lines.push(line);
    }
    lines
}

/// Sodium's colours: rows and tabs at rest and hovered, the description
/// panel, and dimmed text.
const ROW: [f32; 4] = [0.0, 0.0, 0.0, 0x90 as f32 / 255.0];
const ROW_HOVERED: [f32; 4] = [0.0, 0.0, 0.0, 0xE0 as f32 / 255.0];
const PANEL: [f32; 4] = [0.0, 0.0, 0.0, 0xE0 as f32 / 255.0];
const DIM: [f32; 4] = [0.6, 0.6, 0.6, 1.0];
const IMPACT: [f32; 4] = common::rgb(0xAAAAAA);
/// Eternal: group headings.
const HEADER: [f32; 4] = common::rgb(0xFFFF55);

/// Sizes in GUI pixels.
const MARGIN: f32 = 10.0;
const TAB_H: f32 = 18.0;
const ROW_W: f32 = 210.0;
const ROW_H: f32 = 18.0;
const GROUP_GAP: f32 = 4.0;
const TRACK_W: f32 = 90.0;
/// Eternal: the narrowest a slider's track shrinks to beside a long name.
const MIN_TRACK_W: f32 = 30.0;
const PANEL_W: f32 = 200.0;
const DONE_W: f32 = 65.0;

impl MainMenu {
    /// The groups of options on `tab`.
    fn video_groups(&mut self, tab: VideoTab, sw: f32, sh: f32) -> Vec<Vec<Opt>> {
        let _ = (sw, sh);
        match tab {
            VideoTab::General => {
                let rd_frac = ((self.render_distance as f32 - 2.0)
                    / (self.render_distance_max() as f32 - 2.0))
                    .clamp(0.0, 1.0);
                let sd_frac = (self.simulation_distance as f32 - 5.0) / 27.0;
                let mf_frac = (self.max_framerate as f32 - 10.0) / 250.0;
                let mf = if self.max_framerate >= super::super::MAX_FRAMERATE_UNLIMITED {
                    "Max Framerate: Unlimited".to_string()
                } else {
                    format!("Max Framerate: {} fps", self.max_framerate)
                };
                let gui = if self.gui_scale_setting == 0 {
                    "GUI Scale: Auto".to_string()
                } else {
                    format!("GUI Scale: {}", self.gui_scale_setting)
                };
                let fullscreen = match self.display_mode {
                    DisplayMode::Windowed => "Fullscreen: Windowed",
                    DisplayMode::Borderless => "Fullscreen: Borderless",
                    DisplayMode::Fullscreen => "Fullscreen: Exclusive",
                };
                let mut simulation = slider(
                    "Simulation Distance:",
                    format!("Simulation Distance: {} chunks", self.simulation_distance),
                    sd_frac,
                    "How far away entities and blocks keep ticking. The server decides this; \
                     in singleplayer it follows the world's own setting.",
                    "High",
                );
                simulation.enabled = false;
                vec![
                    vec![
                        slider(
                            "Render Distance:",
                            format!("Render Distance: {} chunks", self.render_distance),
                            rd_frac,
                            "How far away terrain is drawn. Higher distances show more of the \
                             world, but take more memory and time to load and draw.",
                            "High",
                        ),
                        simulation,
                        slider(
                            BRIGHTNESS,
                            brightness_label(self.brightness),
                            self.brightness,
                            "How bright the darkest places are. Moody keeps vanilla's dark \
                             nights and caves; Bright lifts them.",
                            "Low",
                        ),
                    ],
                    vec![
                        button(
                            gui,
                            "The size of the interface. Auto picks the largest that fits the \
                             window.",
                            "Low",
                        ),
                        button(
                            fullscreen,
                            "Windowed, borderless fullscreen over the whole screen, or \
                             exclusive fullscreen, which takes the display over.",
                            "Low",
                        ),
                        button(
                            format!("VSync: {}", self.vsync.label()),
                            "ON waits for the monitor before showing each frame, so frames \
                             come evenly and never tear; a Max Framerate close to the \
                             monitor's refresh rate is left to VSync. Mailbox shows the newest \
                             finished frame at each refresh: low latency and no tearing, but \
                             set a Max Framerate to keep the graphics card from drawing flat \
                             out. OFF shows frames at once and may tear. Where the \
                             computer lacks Mailbox or OFF, ON is used.",
                            "Varies",
                        ),
                        slider(
                            "Max Framerate:",
                            mf,
                            mf_frac,
                            "The most frames drawn each second. Lower limits save power and \
                             heat; Unlimited draws as fast as the computer can.",
                            "Varies",
                        ),
                        button(
                            format!(
                                "{INACTIVITY_FPS_LIMIT} {}",
                                self.inactivity_fps_limit.label()
                            ),
                            self.inactivity_fps_limit.tooltip(),
                            "Low",
                        ),
                        // Eternal: see `unfocused_fps`.
                        button(
                            format!(
                                "{} {}",
                                super::super::unfocused_fps::LABEL,
                                self.unfocused_fps.label()
                            ),
                            self.unfocused_fps.tooltip(),
                            "Low",
                        ),
                    ],
                    vec![
                        // Eternal: `ui::raised`.
                        slider(
                            HOTBAR_HEIGHT,
                            crate::ui::raised::label(self.hotbar_height),
                            f32::from(self.hotbar_height) / f32::from(crate::ui::raised::MAX),
                            "Lifts the hotbar, the bars above it, the item name, the action \
                             bar and the chat up the screen, so a taskbar or the screen's \
                             edge doesn't cover them. In GUI pixels.",
                            "Low",
                        ),
                        button(
                            format!("Attack Indicator: {}", self.attack_indicator.label()),
                            "Where the attack cooldown shows: under the crosshair, beside the \
                             hotbar, or not at all.",
                            "Low",
                        ),
                        button(
                            if self.show_autosave_indicator {
                                "Show Autosave Indicator: ON"
                            } else {
                                "Show Autosave Indicator: OFF"
                            },
                            "Shows a small notice while singleplayer saves the world.",
                            "Low",
                        ),
                        button(
                            if self.vignette {
                                "Vignette: ON"
                            } else {
                                "Vignette: OFF"
                            },
                            "Darkens the corners of the screen, as vanilla does.",
                            "Low",
                        ),
                    ],
                ]
            }
            VideoTab::Quality => {
                let (blur_label, blur_frac) = self.menu_background_blur_slider();
                let (fade_label, fade_frac) = self.chunk_fade_slider();
                let mipmap_frac =
                    f32::from(self.mipmap_levels) / f32::from(super::super::MAX_MIPMAP_LEVELS);
                vec![
                    vec![
                        button(
                            format!("Clouds: {}", self.cloud_mode.label()),
                            "How clouds are drawn: Fancy as 3D volumes, Fast as flat \
                             layers, or not at all.",
                            "Low",
                        ),
                        button(
                            format!("{PARTICLES} {}", particles_name(self.particles)),
                            "How many particles show: All, Decreased or Minimal.",
                            "Medium",
                        ),
                        button(
                            if self.entity_shadows {
                                "Entity Shadows: ON"
                            } else {
                                "Entity Shadows: OFF"
                            },
                            "Draws the round shadows under mobs, players and items.",
                            "Low",
                        ),
                    ],
                    vec![
                        button(
                            format!("{SMOOTH_LIGHTING} {}", on_off(self.smooth_lighting)),
                            "Shades corners and edges where blocks meet, as light would \
                             gather there.",
                            "Low",
                        ),
                        button(
                            format!(
                                "{LEAVES} {}",
                                if self.fast_leaves { "Fast" } else { "Fancy" }
                            ),
                            "Fancy leaves show through their gaps. Fast leaves are solid, \
                             and the faces between them aren't drawn: much less to draw in \
                             forests.",
                            "Medium",
                        ),
                        slider(
                            BIOME_BLEND,
                            biome_blend_label(self.biome_blend),
                            f32::from(self.biome_blend)
                                / crate::renderer::chunk::mesh_options::MAX_BIOME_BLEND as f32,
                            "How far grass, leaf and water colours blend between biomes. \
                             Wider blends are smoother but take longer to build chunks.",
                            "Medium",
                        ),
                        slider(
                            ENTITY_DISTANCE,
                            format!("{ENTITY_DISTANCE} {:.0}%", self.entity_distance * 100.0),
                            (self.entity_distance - 0.5) / 4.5,
                            "How far away entities are drawn, as a share of vanilla's \
                             distances.",
                            "Medium",
                        ),
                    ],
                    vec![
                        slider(
                            WEATHER_RADIUS,
                            format!("{WEATHER_RADIUS} {}", self.weather_radius),
                            f32::from(self.weather_radius - 3) / 7.0,
                            "How many blocks around you rain and snow fall.",
                            "Low",
                        ),
                        slider(
                            CLOUD_RANGE,
                            format!(
                                "{CLOUD_RANGE} {} chunks",
                                cloud_range_chunks(self.cloud_range)
                            ),
                            (cloud_range_chunks(self.cloud_range) - 2) as f32
                                / (crate::renderer::view_options::max_cloud_range() - 2) as f32,
                            "How far away clouds are drawn.",
                            "Low",
                        ),
                        button(
                            format!("{ANISOTROPY} {}", anisotropy_name(self.anisotropy)),
                            "Keeps textures sharp when seen at a slant, such as the ground \
                             ahead. Needs Mipmap Levels; applies when Video Settings closes.",
                            "Low",
                        ),
                    ],
                    // Eternal: the world drawn at another size.
                    vec![
                        slider(
                            RENDER_SCALE,
                            format!("{} {}%", RENDER_SCALE, self.render_scale),
                            (self.render_scale as f32 - 50.0) / 100.0,
                            "The size the 3D world is drawn at, as a percent of the window, \
                             then scaled to fit. Lower is faster and softer; above 100% is \
                             sharper and slower. The interface and text stay sharp. Packs \
                             are scaled too.",
                            "Varies",
                        ),
                        button(
                            format!(
                                "Upscale Sharpening: {}",
                                if self.upscale_sharpening { "ON" } else { "OFF" }
                            ),
                            "Sharpens the world after it is scaled to the window, with AMD \
                             FidelityFX Contrast Adaptive Sharpening. Does nothing at 100%.",
                            "Low",
                        ),
                    ],
                    vec![
                        slider(
                            MIPMAP_LEVELS,
                            mipmap_label(self.mipmap_levels),
                            mipmap_frac,
                            "Smooths textures seen from far away or at a slant. The block \
                             textures are rebuilt when Video Settings closes.",
                            "Low",
                        ),
                        slider(
                            CHUNK_FADE,
                            fade_label,
                            fade_frac,
                            "How long in seconds chunks fade in when they're first drawn, if \
                             at all.",
                            "Low",
                        ),
                        slider(
                            MENU_BACKGROUND_BLUR,
                            blur_label,
                            blur_frac,
                            "How much the world behind a menu is blurred.",
                            "Low",
                        ),
                    ],
                    // Eternal: connected textures (`renderer/chunk/ctm`).
                    vec![
                        button(
                            self.connected_textures_label(),
                            "Joins blocks' textures across neighbours where a resource \
                             pack gives connected textures (OptiFine's format).",
                            "Low",
                        ),
                        button(
                            self.connected_glass_label(),
                            "Glass, stained glass and glass panes join up: the frame only \
                             runs around the outside of a connected area.",
                            "Low",
                        ),
                        // Eternal: `renderer/custom_anim`.
                        button(
                            self.custom_animations_label(),
                            "Plays the animations a resource pack gives its textures \
                             (OptiFine's custom animations). Changing it reloads \
                             resources.",
                            "Low",
                        ),
                        button(
                            self.emissive_textures_label(),
                            "Resource packs' emissive textures (OptiFine's emissive.properties) \
                             glow at full brightness, as ore does in the dark.",
                            "Low",
                        ),
                    ],
                    // Eternal: grass, snow and their neighbours
                    // (`renderer/chunk/better_grass`).
                    vec![button(
                        self.better_grass_label(),
                        "Grass, mycelium, podzol, paths and nylium show their top \
                         texture on a side where more of the same lies below: no \
                         step of dirt. Fast does it on every side. Snow also covers \
                         plants beside it. Off is vanilla.",
                        "Low",
                    )],
                    // Eternal: resource packs' entity models and textures
                    // (`renderer/optifine_entity`).
                    vec![
                        button(
                            self.custom_entity_models_label(),
                            "Draws mobs with the models a resource pack gives them \
                             (OptiFine's custom entity models).",
                            "Low",
                        ),
                        button(
                            self.random_entity_textures_label(),
                            "Mobs wear the textures a resource pack varies by mob, name, \
                             biome and more, with glowing (emissive) parts.",
                            "Low",
                        ),
                        button(
                            self.custom_item_textures_label(),
                            "Items, armor and elytra wear the textures and models a resource \
                             pack gives them by name, damage, enchantment and more \
                             (OptiFine's custom item textures).",
                            "Low",
                        ),
                    ],
                ]
            }
            VideoTab::Performance => {
                let cd = chunks_label(
                    CHUNK_DETAIL,
                    self.chunk_detail,
                    self.chunk_detail >= super::super::CHUNK_DETAIL_OFF,
                );
                let dt = chunks_label(
                    DISTANT_TERRAIN,
                    self.distant_terrain,
                    self.distant_terrain == 0,
                );
                let cd_frac = (self
                    .chunk_detail
                    .saturating_sub(super::super::CHUNK_DETAIL_MIN)
                    as f32
                    / super::super::CHUNK_DETAIL_SPAN)
                    .clamp(0.0, 1.0);
                let dt_frac = super::super::distant_terrain_step(self.distant_terrain) as f32
                    / super::super::DISTANT_TERRAIN_STEPS as f32;
                vec![
                    vec![
                        slider(
                            CHUNK_DETAIL,
                            cd,
                            cd_frac,
                            "Past this distance, chunks are drawn with less detail: small \
                             plants and hidden faces go first.",
                            "Medium",
                        ),
                        slider(
                            DISTANT_TERRAIN,
                            dt,
                            dt_frac,
                            "How far simplified terrain is drawn past the render distance, so \
                             the horizon shows land instead of fog.",
                            "Medium",
                        ),
                        button(
                            self.generate_distant_label(),
                            "In singleplayer, generates the land past what you've explored \
                             from the world's seed, so Distant Terrain shows it before you go \
                             there.",
                            "Medium",
                        ),
                    ],
                    vec![
                        button(
                            self.entity_culling_label(),
                            "Skips drawing mobs and players hidden behind solid blocks.",
                            "Low",
                        ),
                        button(
                            self.dynamic_lights_label(),
                            "Held torches, dropped glowstone, burning mobs and other light \
                             sources light up their surroundings as they move. Fast updates \
                             other mobs' light twice a second; Fancy follows them every frame.",
                            "Low",
                        ),
                        button(
                            self.dynamic_light_entities_label(),
                            "Whether mobs, other players and dropped items give off dynamic \
                             light. Off leaves only the light you hold yourself.",
                            "Low",
                        ),
                        button(
                            self.leaf_culling_label(),
                            "Depth skips leaf faces buried three leaves deep in a canopy, so \
                             trees look the same from outside. Check skips faces with a leaf on \
                             both sides, and Fast every face between two leaves.",
                            "Low",
                        ),
                        button(
                            self.beam_culling_label(),
                            "Skips the parts of a beam that are off screen or behind terrain.",
                            "Low",
                        ),
                        button(
                            self.sign_text_culling_label(),
                            "Skips sign text on the side facing away from you.",
                            "Low",
                        ),
                        button(
                            self.frame_culling_label(),
                            "Skips item frame and painting faces and contents you can't see.",
                            "Low",
                        ),
                        button(
                            self.weather_culling_label(),
                            "Skips rain and snow hidden behind terrain.",
                            "Low",
                        ),
                        button(
                            self.async_particles_label(),
                            "Moves particle physics and building to other CPU cores, so big \
                             bursts of smoke and flames cost the main thread much less.",
                            "Low",
                        ),
                    ],
                ]
            }
            VideoTab::Shaders => vec![vec![
                button(
                    format!(
                        "{SHADER_PACK} {}",
                        self.shader_pack.as_deref().unwrap_or("OFF")
                    ),
                    "The shader pack in the shaderpacks folder to draw the world with. Click to \
                     go to the next one, or back to none.",
                    "High",
                ),
                // Eternal: the built-in native shader's options.
                {
                    let mut quality = button(
                        format!(
                            "{} {}",
                            super::super::native_shader_options::QUALITY,
                            self.native_shader.quality.label()
                        ),
                        "How sharp and how far the built-in shaders' shadows reach and how \
                         smooth their edges are. Applies to Eternal Classic and Eternal Vivid.",
                        "High",
                    );
                    quality.enabled = self.native_shader_selected();
                    quality
                },
                {
                    let mut shadows = button(
                        format!(
                            "{} {}",
                            super::super::native_shader_options::SHADOWS,
                            if self.native_shader.shadows {
                                "On"
                            } else {
                                "Off"
                            }
                        ),
                        "Whether the sun and moon cast shadows in the built-in shaders.",
                        "High",
                    );
                    shadows.enabled = self.native_shader_selected();
                    shadows
                },
                {
                    let mut updates = button(
                        format!(
                            "{} {}",
                            super::super::native_shader_options::SHADOW_UPDATES,
                            self.native_shader.shadow_updates.label()
                        ),
                        "How often the built-in shaders redraw the shadow map. Smart keeps it while \
                         the view, sun and terrain are unchanged; Half Rate also redraws at most \
                         every other frame while you move.",
                        "Low",
                    );
                    updates.enabled = self.native_shader_selected();
                    updates
                },
                {
                    let mut waving = button(
                        format!(
                            "{} {}",
                            super::super::native_shader_options::WAVING,
                            if self.native_shader.waving_foliage {
                                "On"
                            } else {
                                "Off"
                            }
                        ),
                        "Whether leaves, grass, flowers, crops and vines sway in the wind in \
                         the built-in shaders.",
                        "High",
                    );
                    waving.enabled = self.native_shader_selected();
                    waving
                },
                {
                    let mut bloom = button(
                        format!(
                            "{} {}",
                            super::super::native_shader_options::BLOOM,
                            if self.native_shader.bloom {
                                "On"
                            } else {
                                "Off"
                            }
                        ),
                        "A soft glow around bright lights such as torches, lava, glowstone and the sun in \
                         the built-in shaders.",
                        "Medium",
                    );
                    bloom.enabled = self.native_shader_selected();
                    bloom
                },
                {
                    let mut shafts = button(
                        format!(
                            "{} {}",
                            super::super::native_shader_options::SHAFTS,
                            if self.native_shader.light_shafts {
                                "On"
                            } else {
                                "Off"
                            }
                        ),
                        "Beams of light that stream past trees and hills towards the sun or moon in the \
                         built-in shaders.",
                        "Medium",
                    );
                    shafts.enabled = self.native_shader_selected();
                    shafts
                },
                // Eternal: the pack's own settings, once one is on.
                {
                    let mut settings = button(
                        super::super::shader_settings::SHADER_SETTINGS,
                        "The selected shader pack's own options, with its pages, \
                         profiles and tooltips. Changes apply when you press Apply or Done.",
                        "Low",
                    );
                    settings.impact = None;
                    settings.enabled = self.shader_pack.is_some() && !self.native_shader_selected();
                    settings
                },
                // Eternal: shader packs from Modrinth.
                {
                    let mut browse = button(
                        super::BROWSE_SHADERS,
                        "Search Modrinth for shader packs and install them into the \
                         shaderpacks folder.",
                        "Low",
                    );
                    browse.impact = None;
                    browse
                },
            ]],
            VideoTab::Profiles => super::super::profiles::PROFILES
                .iter()
                .map(|name| {
                    let mut load = button(
                        format!("{LOAD_PROFILE} {name}"),
                        format!(
                            "Puts the {name} profile back. {}",
                            self.profile_summary(name)
                        ),
                        "Low",
                    );
                    load.impact = None;
                    let mut save = button(
                        format!("{SAVE_PROFILE} {name}"),
                        format!(
                            "Saves the current field of view, render distance, mouse speed, \
                             framerate and effects as {name}{}.",
                            if self.profile_saved(name) {
                                ", replacing what it held"
                            } else {
                                ""
                            }
                        ),
                        "Low",
                    );
                    save.impact = None;
                    vec![load, save]
                })
                .collect(),
            VideoTab::Controls => self.controls_groups(),
            VideoTab::Chat => self.chat_groups(),
            VideoTab::Accessibility => self.accessibility_groups(),
            VideoTab::Plugins => self.plugin_groups(),
            VideoTab::Voice => self.voice_groups(),
            VideoTab::Updates => {
                let (value, tooltip) = client_updates_text(self.update_channel());
                let mut updates = button(format!("{CLIENT_UPDATES} {value}"), tooltip, "Low");
                updates.impact = None;
                vec![vec![updates]]
            }
        }
    }

    /// Video Settings, on its current tab.
    pub(in crate::ui::menu) fn build_video_settings(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        // Eternal: back to wherever Settings opened from: Options, the title
        // screen, or chat.
        if input.escape {
            self.set_screen(self.settings_back.clone_screen(), key_bindings);
            return empty_result();
        }
        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let px = |v: f32| v * gs;
        let cursor = input.cursor;
        let text_w = |text: &str| text_width_fn(text, fs);
        let mut elements = vec![MenuElement::BlurBackground];
        common::push_menu_background(&mut elements, sw, sh);
        let mut any_hovered = false;
        let mut any_clicked = false;

        let text = |elements: &mut Vec<MenuElement>, x: f32, y: f32, s: &str, color| {
            elements.push(MenuElement::Text {
                x,
                y,
                text: s.into(),
                scale: fs,
                color,
                centered: false,
            });
        };
        let rect = |elements: &mut Vec<MenuElement>, [x, y, w, h]: [f32; 4], color| {
            elements.push(MenuElement::Rect {
                x,
                y,
                w,
                h,
                corner_radius: 0.0,
                color,
            });
        };
        let text_y = |y: f32, h: f32| y + (h - fs) / 2.0 + px(1.0);

        // Tabs, Sodium's flat buttons: the open one underlined.
        let mut tab_x = px(MARGIN);
        let mut tab_y = px(6.0);
        for &tab in VideoTab::all() {
            let name = tab.name();
            let w = text_w(name) + px(16.0);
            // Eternal: tabs that don't fit wrap to a second row.
            if tab_x > px(MARGIN) && tab_x + w > sw - px(MARGIN) {
                tab_x = px(MARGIN);
                tab_y += px(TAB_H + 2.0);
            }
            let area = [tab_x, tab_y, w, px(TAB_H)];
            #[cfg(feature = "test-harness")]
            crate::harness::buttons::note(name, area);
            let hovered = common::hit_test(cursor, area);
            any_hovered |= hovered;
            rect(&mut elements, area, if hovered { ROW_HOVERED } else { ROW });
            let open = self.video_tab == tab;
            text(
                &mut elements,
                tab_x + px(8.0),
                text_y(tab_y, px(TAB_H)),
                name,
                if open || hovered { WHITE } else { DIM },
            );
            if open {
                rect(
                    &mut elements,
                    [tab_x, tab_y + px(TAB_H) - px(1.0), w, px(1.0)],
                    WHITE,
                );
            }
            if hovered && input.clicked && !open {
                self.video_tab = tab;
                self.scroll_offset = 0.0;
                self.active_slider = None;
                any_clicked = true;
            }
            tab_x += w + px(2.0);
        }

        // The options, in groups, scrolled when they overflow.
        let groups = self.video_groups(self.video_tab, sw, sh);
        let top = tab_y + px(TAB_H) + px(8.0);
        let bottom = sh - px(6.0 + TAB_H + 6.0);
        let content_h: f32 = groups
            .iter()
            .map(|group| px(ROW_H) * group.len() as f32)
            .sum::<f32>()
            + px(GROUP_GAP) * groups.len().saturating_sub(1) as f32;
        let max_scroll = (content_h - (bottom - top)).max(0.0);
        let col_x = px(MARGIN);
        let row_w = px(ROW_W);
        self.glide_list(
            common::hit_test(cursor, [col_x, top, row_w, bottom - top]),
            -input.scroll_delta * px(ROW_H),
            max_scroll,
        );
        #[cfg(feature = "test-harness")]
        {
            self.scroll_max = max_scroll;
        }
        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: top,
            w: sw,
            h: bottom - top,
        });

        let mut hovered_opt: Option<(&Opt, f32)> = None;
        let mut clicked_label: Option<String> = None;
        let mut slid: Option<(&'static str, f32)> = None;
        let mut y = top - self.scroll_offset;
        let in_view = |cursor: (f32, f32)| cursor.1 >= top && cursor.1 < bottom;
        for group in &groups {
            for opt in group {
                let area = [col_x, y, row_w, px(ROW_H)];
                // Eternal: a heading, in the gold vanilla gives titles.
                if matches!(opt.control, Control::Header) {
                    text(
                        &mut elements,
                        col_x + px(2.0),
                        text_y(y, px(ROW_H)) + px(2.0),
                        &opt.label,
                        HEADER,
                    );
                    y += px(ROW_H);
                    continue;
                }
                #[cfg(feature = "test-harness")]
                crate::harness::buttons::note(&opt.label, area);
                let hit = in_view(cursor) && common::hit_test(cursor, area);
                let active = matches!(opt.control, Control::Slider { prefix, .. }
                    if self.active_slider == Some(prefix));
                let hovered = opt.enabled && (hit || active);
                if hit || active {
                    hovered_opt = Some((opt, y));
                }
                any_hovered |= hovered;
                rect(&mut elements, area, if hovered { ROW_HOVERED } else { ROW });
                let (name, value) = split_label(&opt.label);
                // Eternal: a value too long for the row (a shader pack's file
                // name) is cut with an ellipsis instead of drawing over the
                // name.
                let value = {
                    let room = row_w - px(6.0) * 2.0 - text_w(name) - px(12.0);
                    let value = value
                        .strip_suffix(".zip")
                        .map(str::to_owned)
                        .unwrap_or(value);
                    if text_w(&value) <= room {
                        value
                    } else {
                        let mut cut = value.clone();
                        while !cut.is_empty() && text_w(&format!("{cut}...")) > room {
                            cut.pop();
                        }
                        format!("{cut}...")
                    }
                };
                let color = if opt.enabled { WHITE } else { DIM };
                text(
                    &mut elements,
                    col_x + px(6.0),
                    text_y(y, px(ROW_H)),
                    name,
                    color,
                );
                let value_right = col_x + row_w - px(6.0);
                // Eternal: a slider's track takes what the name and value
                // leave of the row, up to its full width, so a long name
                // ("Max Framerate", "Menu Background Blur") and its value
                // never draw over each other.
                let track_w = (value_right
                    - (col_x + px(6.0) + text_w(name) + px(8.0))
                    // Room for a wide value, so the track holds still as
                    // the value's text changes under a drag.
                    - (text_w(&value).max(text_w("Unlimited")) + px(6.0)))
                .clamp(px(MIN_TRACK_W), px(TRACK_W));
                // The ends of a slider's track, so scripts can drag it from
                // one end to the other without knowing where it's drawn.
                #[cfg(feature = "test-harness")]
                if let Control::Slider { prefix, .. } = opt.control {
                    let track_x = value_right - track_w;
                    for (end, x) in [("min", track_x), ("max", track_x + track_w)] {
                        let area = [x - px(1.0), y, px(2.0), px(ROW_H)];
                        crate::harness::buttons::note(&format!("{prefix} {end}"), area);
                    }
                }
                match opt.control {
                    Control::Slider {
                        prefix,
                        value: frac,
                    } if hovered => {
                        // Sodium's slider: a thin track with a handle, the
                        // value to its left.
                        let track_x = value_right - track_w;
                        let mid = y + px(ROW_H) / 2.0;
                        rect(
                            &mut elements,
                            [track_x, mid - px(0.5), track_w, px(1.0)],
                            [1.0, 1.0, 1.0, 0.5],
                        );
                        let handle_x = track_x + frac.clamp(0.0, 1.0) * (track_w - px(2.0));
                        rect(
                            &mut elements,
                            [handle_x, mid - px(4.0), px(2.0), px(8.0)],
                            WHITE,
                        );
                        let vx = track_x - px(6.0) - text_w(&value);
                        text(&mut elements, vx, text_y(y, px(ROW_H)), &value, color);
                        let on_track = common::hit_test(
                            cursor,
                            [track_x - px(4.0), y, track_w + px(8.0), px(ROW_H)],
                        );
                        if input.clicked && hit && on_track {
                            self.active_slider = Some(prefix);
                        }
                        if self.active_slider == Some(prefix) {
                            if input.mouse_held || input.clicked {
                                let v = ((cursor.0 - track_x) / track_w).clamp(0.0, 1.0);
                                slid = Some((prefix, v));
                            } else {
                                self.active_slider = None;
                                any_clicked = true;
                            }
                        }
                        let steps = input.arrow_steps();
                        if hit && steps != 0 {
                            let step = self.slider_key_step(prefix, track_w, gs);
                            slid = Some((prefix, (frac + steps as f32 * step).clamp(0.0, 1.0)));
                        }
                    }
                    _ => {
                        text(
                            &mut elements,
                            value_right - text_w(&value),
                            text_y(y, px(ROW_H)),
                            &value,
                            color,
                        );
                        if hovered && input.clicked && matches!(opt.control, Control::Button) {
                            clicked_label = Some(opt.label.clone());
                        }
                    }
                }
                y += px(ROW_H);
            }
            y += px(GROUP_GAP);
        }
        elements.push(MenuElement::ScissorPop);

        // The hovered option's description, beside its row.
        if let Some((opt, row_y)) = hovered_opt {
            let panel_x = col_x + row_w + px(6.0);
            let panel_w = px(PANEL_W).min(sw - panel_x - px(MARGIN));
            if panel_w > px(60.0) {
                let pad = px(4.0);
                let line_h = px(10.0);
                let mut lines: Vec<(String, [f32; 4])> =
                    wrap(&opt.description, panel_w - 2.0 * pad, &text_w)
                        .into_iter()
                        .map(|line| (line, WHITE))
                        .collect();
                if let Some(impact) = opt.impact {
                    lines.push((String::new(), WHITE));
                    lines.push((format!("Performance Impact: {impact}"), IMPACT));
                }
                if !opt.enabled {
                    lines.push((String::new(), WHITE));
                    lines.push(("Not available here.".to_owned(), IMPACT));
                }
                let panel_h = lines.len() as f32 * line_h + 2.0 * pad - px(2.0);
                let panel_y = row_y.max(top).min(sh - px(MARGIN) - panel_h);
                rect(&mut elements, [panel_x, panel_y, panel_w, panel_h], PANEL);
                for (i, (line, color)) in lines.iter().enumerate() {
                    text(
                        &mut elements,
                        panel_x + pad,
                        panel_y + pad + i as f32 * line_h,
                        line,
                        *color,
                    );
                }
            }
        }

        // Done, bottom right as Sodium has it.
        let done = [
            sw - px(MARGIN + DONE_W),
            sh - px(6.0 + TAB_H),
            px(DONE_W),
            px(TAB_H),
        ];
        #[cfg(feature = "test-harness")]
        crate::harness::buttons::note("Done", done);
        let done_hovered = common::hit_test(cursor, done);
        any_hovered |= done_hovered;
        rect(
            &mut elements,
            done,
            if done_hovered { ROW_HOVERED } else { ROW },
        );
        let done_label = "Done";
        text(
            &mut elements,
            done[0] + (done[2] - text_w(done_label)) / 2.0,
            text_y(done[1], done[3]),
            done_label,
            WHITE,
        );

        // Eternal: the Plugins tab's rows have handlers of their own.
        let plugins = self.video_tab == VideoTab::Plugins;
        let voice = self.video_tab == VideoTab::Voice;
        if let Some((prefix, v)) = slid {
            if plugins {
                self.apply_plugin_slider(prefix, v);
            } else if voice {
                self.apply_voice_slider(prefix, v);
            } else {
                self.apply_slider(prefix, v);
            }
        }
        if let Some(label) = clicked_label {
            any_clicked = true;
            if plugins {
                self.apply_plugin_click(&label, key_bindings);
            } else if voice {
                self.apply_voice_click(&label);
            } else if label == settings_tabs::KEY_BINDS {
                self.set_screen(Screen::OptionsKeybinds, key_bindings);
            } else {
                self.apply_option_click(&label, sw, sh, key_bindings);
            }
        }
        if done_hovered && input.clicked {
            any_clicked = true;
            self.set_screen(self.settings_back.clone_screen(), key_bindings);
        }

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: any_clicked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_split_into_sodiums_name_and_value() {
        assert_eq!(split_label("VSync: ON"), ("VSync", "On".to_owned()));
        assert_eq!(
            split_label("Render Distance: 12 chunks"),
            ("Render Distance", "12 chunks".to_owned())
        );
        assert_eq!(
            split_label("Reduce fps when: AFK"),
            ("Reduce fps when", "AFK".to_owned())
        );
    }

    #[test]
    fn descriptions_wrap_at_words() {
        let width = |s: &str| s.len() as f32;
        assert_eq!(
            wrap("one two three four", 9.0, &width),
            ["one two", "three", "four"]
        );
    }
}
