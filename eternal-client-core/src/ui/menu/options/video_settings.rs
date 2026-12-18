//! Eternal: Video Settings, laid out as Sodium's options screen: categories
//! down the left side, colour-coded (`sidebar`; they were tabs across the
//! top), each option a dark row with its name
//! on the left and its value on the right, grouped in blocks, and the
//! hovered option's description and performance impact in a panel beside
//! them. Every row drives the handlers the vanilla-style grid did
//! (`apply_option_click`, `apply_slider`), so what each changes and saves
//! is as it was.

use super::*;

mod settings_tabs;
// Eternal: the categories down the left.
mod sidebar;
// Eternal: the Voice Chat tab.
mod voice_tab;
// Eternal: the search over every settings screen, on Options.
pub mod settings_search;

/// Video Settings' tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VideoTab {
    #[default]
    General,
    Quality,
    Performance,
    Shaders,
    /// Eternal: settings profiles (`ui/menu/profiles.rs`).
    Profiles,
    /// Eternal: Controls and Mouse Settings, Chat Settings, Accessibility
    /// Settings and Plugins, once screens of their own
    /// ([`settings_tabs`]).
    Controls,
    Chat,
    Accessibility,
    Plugins,
    /// Eternal: Zoom's settings (`eternal_input::zoom`).
    Zoom,
    /// Eternal: proximity voice chat (`eternal_net_client::voice`).
    Voice,
    /// Eternal: Discord's rich presence (`eternal_client_services::discord`).
    Discord,
    /// Eternal: which friends service the Friends screen uses.
    Friends,
    /// Eternal: opt-in telemetry (`eternal_client_services::telemetry`).
    Telemetry,
    /// Eternal: options still being tried out, in red.
    Experimental,
}

impl VideoTab {
    fn all() -> &'static [VideoTab] {
        // Eternal: updates are the launcher's job; Settings has no tab for
        // them.
        &[
            Self::General,
            Self::Quality,
            Self::Performance,
            Self::Shaders,
            Self::Controls,
            Self::Chat,
            Self::Accessibility,
            Self::Zoom,
            Self::Plugins,
            Self::Voice,
            Self::Discord,
            Self::Friends,
            Self::Telemetry,
            Self::Profiles,
            Self::Experimental,
        ]
    }

    /// Eternal: the tab a screen merged into Settings became.
    pub fn merged(screen: &Screen) -> Option<Self> {
        Some(match screen {
            Screen::OptionsControls | Screen::OptionsMouse => Self::Controls,
            Screen::OptionsChatSettings => Self::Chat,
            Screen::OptionsAccessibility => Self::Accessibility,
            Screen::OptionsPlugins => Self::Plugins,
            Screen::OptionsZoom => Self::Zoom,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Quality => "Quality",
            Self::Performance => "Performance",
            Self::Shaders => "Shaders",
            Self::Profiles => "Profiles",
            Self::Controls => "Controls",
            Self::Chat => "Chat",
            Self::Accessibility => "Accessibility",
            Self::Plugins => "Plugins",
            Self::Zoom => "Zoom",
            Self::Voice => "Voice Chat",
            Self::Discord => "Discord",
            Self::Friends => "Friends",
            Self::Telemetry => "Telemetry",
            Self::Experimental => "Experimental",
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
    /// Eternal: a read-only level bar, filled to `level` (0 to 1), with a
    /// tick at `mark` when there is one.
    Meter { level: f32, mark: Option<f32> },
}

/// One option row.
pub struct Opt {
    /// The whole `Name: Value` label, as the click handler and the test
    /// harness know the option.
    pub(super) label: String,
    control: Control,
    enabled: bool,
    description: String,
    impact: Option<&'static str>,
    /// Eternal: steps through three or more values, so it never draws as
    /// a checkbox, even when one of them is On or Off.
    cycles: bool,
}

impl Opt {
    fn cycling(self) -> Self {
        Self {
            cycles: true,
            ..self
        }
    }
}

/// Eternal: a level bar row: filled to `level`, green from `mark` up.
fn meter(
    label: impl Into<String>,
    level: f32,
    mark: Option<f32>,
    description: impl Into<String>,
) -> Opt {
    Opt {
        label: label.into(),
        control: Control::Meter { level, mark },
        enabled: true,
        description: description.into(),
        impact: None,
        cycles: false,
    }
}

/// A panel line that ends where text was cut: an ellipsis at its end.
fn layout_ellipsis(line: &str, max_w: f32, width: &dyn Fn(&str) -> f32) -> String {
    let mut s = line.trim_end().to_owned();
    while !s.is_empty() && width(&format!("{s}…")) > max_w {
        s.pop();
    }
    format!("{s}…")
}

fn button(label: impl Into<String>, description: impl Into<String>, impact: &'static str) -> Opt {
    Opt {
        label: label.into(),
        control: Control::Button,
        enabled: true,
        description: description.into(),
        impact: Some(impact),
        cycles: false,
    }
}

/// Eternal: a button row with an optional performance impact, for
/// [`super::toggles::Toggle`] rows.
pub(super) fn button_with_impact(
    label: String,
    description: &'static str,
    impact: Option<&'static str>,
) -> Opt {
    Opt {
        label,
        control: Control::Button,
        enabled: true,
        description: description.to_owned(),
        impact,
        cycles: false,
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
        cycles: false,
    }
}

/// A label's name and its value, as Sodium shows them: no colon, and
/// `On`/`Off` for vanilla's `ON`/`OFF`.
/// Eternal: a row's value in the chosen language: On and Off as vanilla's
/// `options.on`/`options.off`, others as [`eternal_text::lang::ui_str`] finds
/// them.
fn shown_value(value: String) -> String {
    let key = match value.as_str() {
        "On" => "options.on",
        "Off" => "options.off",
        _ => return eternal_text::lang::ui_str(&value).into_owned(),
    };
    if eternal_text::lang::language() == "en_us" {
        return value;
    }
    eternal_text::lang::translate(key).map_or(value, str::to_owned)
}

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
    i32::from(range).clamp(2, eternal_render::renderer::view_options::max_cloud_range())
}

/// Anisotropic Filtering's value.
fn anisotropy_name(samples: u8) -> String {
    if samples <= 1 {
        "Off".to_owned()
    } else {
        format!("{samples}x")
    }
}

/// Eternal: the Experimental page's warning, over its options.
const EXPERIMENTAL_WARNING: &str = "These features are still being tried out. They may be \
     unstable, slow the game down or change in later versions. Turn one off again if \
     anything goes wrong.";

/// Eternal: what each page is for, in the description panel while no
/// setting is pointed at.
fn tab_description(tab: VideoTab) -> &'static str {
    match tab {
        VideoTab::General => "The window, the view and the game's other settings screens.",
        VideoTab::Quality => "How the world looks: lighting, leaves, clouds, particles and more.",
        VideoTab::Performance => "Settings that trade looks for a higher, steadier framerate.",
        VideoTab::Shaders => "Shader packs, their own settings, and more packs from Modrinth.",
        VideoTab::Profiles => {
            "Named sets of your view, mouse and framerate settings, loaded in one click. \
             Click a name to rename it."
        }
        VideoTab::Controls => "Mouse, keys, movement and inventory handling.",
        VideoTab::Chat => "How chat looks and what it shows.",
        VideoTab::Accessibility => "Motion, warnings, sound and text, for easier play.",
        VideoTab::Plugins => "Turn plugins on and off, and set their options.",
        VideoTab::Zoom => "The zoom key: how far, how smooth, and how it looks.",
        VideoTab::Voice => "Proximity voice chat on servers that run it.",
        VideoTab::Discord => {
            "What Discord shows your friends while you play: Eternal Client, \"Playing \
             Minecraft\", and where you are. Turn any piece off, or hide it all."
        }
        VideoTab::Friends => {
            "Which friends service the Friends screen uses. Switching takes effect at once."
        }
        VideoTab::Telemetry => {
            "Anonymous reports that help find crashes and make the client faster. All off \
             unless you turn them on; never your account, servers, worlds or chat."
        }
        VideoTab::Experimental => EXPERIMENTAL_WARNING,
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
/// Eternal: the one highlight colour: the open category, the active
/// profile, the scrollbar's thumb.
const ACCENT: [f32; 4] = common::rgb(0x55FFFF);
/// Eternal: a toggle's value while it is on.
const ON: [f32; 4] = common::rgb(0x55FF55);
/// Eternal: the Experimental page's warning.
const WARNING: [f32; 4] = common::rgb(0xFF5555);

/// Sizes in GUI pixels.
const MARGIN: f32 = 10.0;
/// Eternal: where the sidebar and options start, below the FPS overlay's
/// lines in the top-left corner; the search box sits in this band, right.
const TOP: f32 = 24.0;
const TAB_H: f32 = 18.0;
/// Eternal: the open category's title over the options.
const SECTION_TITLE_H: f32 = 12.0;
/// Eternal: the options column's width, between these as the screen allows.
const ROW_W: f32 = 210.0;
const MAX_ROW_W: f32 = 270.0;
const ROW_H: f32 = 18.0;
const GROUP_GAP: f32 = 4.0;
const TRACK_W: f32 = 90.0;
/// Eternal: the narrowest a slider's track shrinks to beside a long name.
const MIN_TRACK_W: f32 = 30.0;
const PANEL_W: f32 = 200.0;
/// Eternal: the thin scrollbar beside the options.
const SCROLL_W: f32 = 2.0;
const DONE_W: f32 = 65.0;

/// Eternal: the pages the old Options screen led to, now the first group of
/// General: label, screen, description.
pub const PAGES: &[(&str, fn() -> Screen, &str)] = &[
    (
        "Music & Sounds...",
        || Screen::OptionsMusicSounds,
        "Volumes for each kind of sound, and the sound device.",
    ),
    (
        "Skin Customization...",
        || Screen::OptionsSkinCustomization,
        "Which parts of your skin show, and your main hand.",
    ),
    (
        "Key Binds...",
        || Screen::OptionsKeybinds,
        "Every key and mouse button the game uses.",
    ),
    (
        "Resource Packs...",
        || Screen::OptionsResourcePacks,
        "Choose and order resource packs and shader packs.",
    ),
    (
        "Language...",
        || Screen::OptionsLanguage,
        "Pick the game's language, and its font settings.",
    ),
    (
        "Online...",
        || Screen::OptionsOnline,
        "Realms notifications, server listings and the like.",
    ),
    (
        "Credits & Attribution...",
        || Screen::OptionsCredits,
        "Who made the game and this client.",
    ),
];

impl MainMenu {
    /// Opens one of [`PAGES`] when `label` names it. True when it did.
    pub fn open_settings_page(&mut self, label: &str, key_bindings: &KeyBindings) -> bool {
        let Some((_, screen, _)) = PAGES.iter().find(|(l, _, _)| *l == label) else {
            return false;
        };
        if label == "Resource Packs..." {
            self.rescan_packs = true;
        }
        self.set_screen(screen(), key_bindings);
        true
    }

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
                let fov_label = if self.fov == 70 {
                    "FOV: Normal".to_string()
                } else if self.fov >= 110 {
                    "FOV: Quake Pro".to_string()
                } else {
                    format!("FOV: {}", self.fov)
                };
                let fov = slider(
                    "FOV:",
                    fov_label,
                    (self.fov as f32 - 30.0) / 80.0,
                    "How wide the view is, in degrees.",
                    "Low",
                );
                let pages = PAGES
                    .iter()
                    .map(|(label, _, description)| button(*label, *description, "None"))
                    .collect::<Vec<_>>();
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
                    pages,
                    vec![
                        fov,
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
                        )
                        .cycling(),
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
                        )
                        .cycling(),
                        self.toggle_row(&toggles::SHOW_AUTOSAVE_INDICATOR),
                        self.toggle_row(&toggles::VIGNETTE),
                        self.toggle_row(&toggles::PER_SERVER_SETTINGS),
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
                        )
                        .cycling(),
                        button(
                            format!("{PARTICLES} {}", particles_name(self.particles)),
                            "How many particles show: All, Decreased or Minimal.",
                            "Medium",
                        ),
                        self.toggle_row(&toggles::ENTITY_SHADOWS),
                    ],
                    vec![
                        self.toggle_row(&toggles::SMOOTH_LIGHTING),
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
                                / eternal_terrain::chunk::mesh_options::MAX_BIOME_BLEND as f32,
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
                                / (eternal_render::renderer::view_options::max_cloud_range() - 2)
                                    as f32,
                            "How far away clouds are drawn.",
                            "Low",
                        ),
                        button(
                            format!("{ANISOTROPY} {}", anisotropy_name(self.anisotropy)),
                            "Keeps textures sharp when seen at a slant, such as the ground \
                             ahead. Needs Mipmap Levels.",
                            "Low",
                        )
                        .cycling(),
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
                        self.toggle_row(&toggles::UPSCALE_SHARPENING),
                    ],
                    vec![
                        slider(
                            MIPMAP_LEVELS,
                            mipmap_label(self.mipmap_levels),
                            mipmap_frac,
                            "Smooths textures seen from far away or at a slant.",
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
                        self.toggle_row(&toggles::CONNECTED_TEXTURES),
                        self.toggle_row(&toggles::CONNECTED_GLASS),
                        // Eternal: `renderer/custom_anim`.
                        self.toggle_row(&toggles::CUSTOM_ANIMATIONS),
                        self.toggle_row(&toggles::EMISSIVE_TEXTURES),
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
                        self.toggle_row(&toggles::CUSTOM_ENTITY_MODELS),
                        self.toggle_row(&toggles::RANDOM_ENTITY_TEXTURES),
                        self.toggle_row(&toggles::CUSTOM_ITEM_TEXTURES),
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
                    ],
                    vec![
                        self.toggle_row(&toggles::ENTITY_CULLING),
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
                        self.toggle_row(&toggles::BEAM_CULLING),
                        self.toggle_row(&toggles::SIGN_TEXT_CULLING),
                        self.toggle_row(&toggles::FRAME_CULLING),
                        self.toggle_row(&toggles::WEATHER_CULLING),
                        self.toggle_row(&toggles::ASYNC_PARTICLES),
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
                )
                .cycling(),
                // Eternal: the pack's own settings, once one is on.
                {
                    let mut settings = button(
                        super::super::shader_settings::SHADER_SETTINGS,
                        "The selected shader pack's own options, with its pages, \
                         profiles and tooltips. Changes apply at once.",
                        "Low",
                    );
                    settings.impact = None;
                    settings.enabled = self.shader_pack.is_some();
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
            VideoTab::Profiles => self
                .profile_index()
                .profiles
                .iter()
                .map(|entry| {
                    let name = entry.name.as_str();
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
            VideoTab::Zoom => self.zoom_groups(),
            VideoTab::Voice => self.voice_groups(),
            VideoTab::Discord => self.discord_groups(),
            VideoTab::Friends => self.friends_service_groups(),
            VideoTab::Telemetry => self.telemetry_groups(),
            // Eternal: options still being tried out.
            VideoTab::Experimental => {
                vec![vec![self.toggle_row(&toggles::GENERATE_DISTANT_TERRAIN)]]
            }
        }
    }

    /// Video Settings, on its current tab.
    pub fn build_video_settings(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        // Eternal: a typed search lists matching options in place of the
        // tabs; Esc empties it first.
        if self.clear_settings_search_on_escape(input) {
            return empty_result();
        }
        if !settings_search::capturing() && !self.settings_search.field.value().trim().is_empty() {
            return self.build_settings_search(sw, sh, input, text_width_fn, key_bindings);
        }
        // Eternal: Esc ends a profile's rename before it leaves Settings.
        if input.escape && self.renaming_profile.is_some() {
            self.end_profile_rename(false);
            return empty_result();
        }
        // Eternal: back to wherever Settings opened from: the title screen,
        // the pause menu, or chat.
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

        // Eternal: the categories down the left, colour-coded.
        let bottom = sh - px(6.0 + TAB_H + 6.0);
        // Eternal: the search box heads the categories.
        self.push_settings_search_box(&mut elements, sw, sh, input, text_width_fn);
        let sidebar = sidebar::push_sidebar(
            &mut elements,
            self.video_tab,
            cursor,
            input.clicked,
            gs,
            px(TOP + settings_search::BOX_H + 2.0),
            bottom,
        );
        any_hovered |= sidebar.hovered;
        if let Some(tab) = sidebar.clicked {
            self.end_profile_rename(true);
            self.video_tab = tab;
            self.scroll_offset = 0.0;
            self.active_slider = None;
            any_clicked = true;
        }
        let col_x = sidebar.right + px(8.0);
        // Eternal: the column widens on a wide screen, leaving room for the
        // description panel, so long values (a shader pack's name) fit.
        let row_w = (sw - col_x - px(MARGIN + 8.0 + PANEL_W)).clamp(px(ROW_W), px(MAX_ROW_W));
        // The open category's name over its options.
        text(
            &mut elements,
            col_x + px(2.0),
            px(TOP) + px(SECTION_TITLE_H) - fs - px(1.0),
            &eternal_text::lang::ui_str(self.video_tab.name()),
            self.video_tab.color(),
        );
        rect(
            &mut elements,
            [col_x, px(TOP + SECTION_TITLE_H), row_w, px(1.0)],
            self.video_tab.color(),
        );

        // The options, in groups, scrolled when they overflow.
        let mut groups = self.video_groups(self.video_tab, sw, sh);
        // Eternal: a page's first heading repeating the title above it goes.
        if let Some(first) = groups.first_mut()
            && first.first().is_some_and(|opt| {
                matches!(opt.control, Control::Header)
                    && opt.label.eq_ignore_ascii_case(self.video_tab.name())
            })
        {
            first.remove(0);
            if first.is_empty() {
                groups.remove(0);
            }
        }
        let mut top = px(TOP + SECTION_TITLE_H + 4.0);
        // Eternal: Experimental says what it is before its options.
        if self.video_tab == VideoTab::Experimental {
            let pad = px(4.0);
            let line_h = px(10.0);
            let lines = wrap(EXPERIMENTAL_WARNING, row_w - 2.0 * pad, &text_w);
            let box_h = lines.len() as f32 * line_h + 2.0 * pad - px(2.0);
            rect(
                &mut elements,
                [col_x, top, row_w, box_h],
                [0.35, 0.0, 0.0, 0.6],
            );
            rect(&mut elements, [col_x, top, px(2.0), box_h], WARNING);
            for (i, line) in lines.iter().enumerate() {
                text(
                    &mut elements,
                    col_x + pad + px(2.0),
                    top + pad + i as f32 * line_h,
                    line,
                    WARNING,
                );
            }
            top += box_h + px(GROUP_GAP);
        }
        let profiles = self.video_tab == VideoTab::Profiles;
        let content_h: f32 = if profiles {
            self.profile_rows_height(gs)
        } else {
            groups
                .iter()
                .map(|group| px(ROW_H) * group.len() as f32)
                .sum::<f32>()
                + px(GROUP_GAP) * groups.len().saturating_sub(1) as f32
        };
        let max_scroll = (content_h - (bottom - top)).max(0.0);
        self.glide_list(
            common::hit_test(cursor, [col_x, top, row_w, bottom - top]),
            -input.scroll_delta * px(ROW_H),
            max_scroll,
        );
        // Eternal: a thin scrollbar when the page runs past the bottom.
        let scroll_x = col_x + row_w + px(2.0);
        any_hovered |= self.drag_scrollbar(
            input,
            scroll_x - px(2.0),
            top,
            bottom - top,
            content_h,
            gs,
            px(16.0),
        );
        #[cfg(feature = "test-harness")]
        {
            self.scroll_max = max_scroll;
        }
        if max_scroll > 0.0 {
            let h = bottom - top;
            // A window under ~86 px tall leaves `h` below 16, and `clamp`
            // panics when its minimum passes its maximum.
            let h = h.max(0.0);
            let thumb_h = (h * h / content_h).clamp(px(16.0).min(h), h);
            let thumb_y = top + (self.scroll_offset / max_scroll) * (h - thumb_h);
            rect(&mut elements, [scroll_x, top, px(SCROLL_W), h], ROW);
            rect(
                &mut elements,
                [scroll_x, thumb_y, px(SCROLL_W), thumb_h],
                if self.scrollbar_drag.is_some() {
                    WHITE
                } else {
                    ACCENT
                },
            );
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
        let mut profile_tip: Option<(String, f32)> = None;
        if profiles {
            let rows = self.push_profile_rows(
                &mut elements,
                [col_x, y, row_w],
                (top, bottom),
                input,
                text_width_fn,
                gs,
            );
            any_hovered |= rows.hovered;
            any_clicked |= rows.clicked;
            profile_tip = rows.tip;
        }
        let groups = if profiles { Vec::new() } else { groups };
        for group in &groups {
            for opt in group {
                let area = [col_x, y, row_w, px(ROW_H)];
                // Eternal: a heading, in the gold vanilla gives titles.
                if matches!(opt.control, Control::Header) {
                    eternal_gui::group(
                        &elements,
                        &format!("header/{}", eternal_gui::slug(&opt.label)),
                    );
                    text(
                        &mut elements,
                        col_x + px(2.0),
                        text_y(y, px(ROW_H)) + px(2.0),
                        &eternal_text::lang::ui_str(&opt.label),
                        HEADER,
                    );
                    y += px(ROW_H);
                    continue;
                }
                #[cfg(feature = "test-harness")]
                crate::ui::harness_buttons::note(&opt.label, area);
                let hit = in_view(cursor) && common::hit_test(cursor, area);
                let active = matches!(opt.control, Control::Slider { prefix, .. }
                    if self.active_slider == Some(prefix));
                let hovered = opt.enabled && (hit || active);
                if hit || active {
                    hovered_opt = Some((opt, y));
                }
                any_hovered |= hovered;
                // Eternal: each row is a named group (`row/render_distance`).
                eternal_gui::group(&elements, &format!("row/{}", eternal_gui::slug(&opt.label)));
                rect(&mut elements, area, if hovered { ROW_HOVERED } else { ROW });
                let (name, value) = split_label(&opt.label);
                // Eternal: a row that opens a screen of its own drops the
                // dots for an arrow at its end.
                let submenu = value.is_empty() && name.ends_with("...");
                let name = name.strip_suffix("...").unwrap_or(name);
                let toggle = matches!(opt.control, Control::Button)
                    && !opt.cycles
                    && (value == "On" || value == "Off");
                let toggle_on = value == "On";
                // Eternal: drawn in the chosen language; clicks and the
                // harness still go by the English label.
                let name_shown = eternal_text::lang::ui_str(name);
                let name = name_shown.as_ref();
                let value = shown_value(value);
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
                        crate::ui::harness_buttons::note(&format!("{prefix} {end}"), area);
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
                    Control::Meter { level, mark } => {
                        let track_x = value_right - track_w;
                        let mid = y + px(ROW_H) / 2.0;
                        let h = px(4.0);
                        rect(
                            &mut elements,
                            [track_x, mid - h / 2.0, track_w, h],
                            [1.0, 1.0, 1.0, 0.15],
                        );
                        let level = level.clamp(0.0, 1.0);
                        let open = mark.is_none_or(|m| level >= m);
                        rect(
                            &mut elements,
                            [track_x, mid - h / 2.0, track_w * level, h],
                            if open { ON } else { DIM },
                        );
                        if let Some(m) = mark {
                            let mx = track_x + m.clamp(0.0, 1.0) * (track_w - px(1.0));
                            rect(&mut elements, [mx, mid - px(4.0), px(1.0), px(8.0)], WHITE);
                        }
                        let vx = track_x - px(6.0) - text_w(&value);
                        text(&mut elements, vx, text_y(y, px(ROW_H)), &value, color);
                    }
                    _ if submenu => {
                        text(
                            &mut elements,
                            value_right - text_w(">"),
                            text_y(y, px(ROW_H)),
                            ">",
                            if hovered { WHITE } else { DIM },
                        );
                        if hovered && input.clicked {
                            clicked_label = Some(opt.label.clone());
                        }
                    }
                    _ if toggle => {
                        // Eternal: a box, filled while on, and the value in
                        // green or grey, so what's active shows at a glance.
                        let on = toggle_on;
                        let b = px(7.0);
                        let bx = value_right - b;
                        let by = y + (px(ROW_H) - b) / 2.0;
                        let edge = if !opt.enabled {
                            DIM
                        } else if on {
                            ON
                        } else {
                            [0.55, 0.55, 0.55, 1.0]
                        };
                        rect(&mut elements, [bx, by, b, b], edge);
                        rect(
                            &mut elements,
                            [bx + px(1.0), by + px(1.0), b - px(2.0), b - px(2.0)],
                            if on && opt.enabled {
                                ON
                            } else {
                                [0.0, 0.0, 0.0, 1.0]
                            },
                        );
                        let value_color = if !opt.enabled {
                            DIM
                        } else if on {
                            ON
                        } else {
                            [0.55, 0.55, 0.55, 1.0]
                        };
                        text(
                            &mut elements,
                            bx - px(4.0) - text_w(&value),
                            text_y(y, px(ROW_H)),
                            &value,
                            value_color,
                        );
                        if hovered && input.clicked {
                            clicked_label = Some(opt.label.clone());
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
        eternal_gui::group_end(&elements);
        elements.push(MenuElement::ScissorPop);

        // Eternal: the description panel, fixed beside the options: the
        // hovered option's description, else what the page is for.
        {
            let panel_x = col_x + row_w + px(8.0);
            let panel_w = px(PANEL_W).min(sw - panel_x - px(MARGIN));
            // Eternal: too narrow to read (a small window), the hovered
            // setting's description comes up as a tooltip instead.
            if panel_w <= px(140.0) {
                if let Some((opt, _)) = hovered_opt {
                    let wrap_w = px(200.0).min(sw - px(24.0));
                    let mut tip = Vec::new();
                    let (name, _) = split_label(&opt.label);
                    tip.push(
                        eternal_render::renderer::pipelines::menu_overlay::TooltipLine::new(
                            name.trim_end_matches('.').to_owned(),
                            ACCENT,
                        ),
                    );
                    for line in wrap(&opt.description, wrap_w, &text_w) {
                        tip.push(
                            eternal_render::renderer::pipelines::menu_overlay::TooltipLine::new(
                                line, WHITE,
                            ),
                        );
                    }
                    if let Some(impact) = opt.impact {
                        tip.push(
                            eternal_render::renderer::pipelines::menu_overlay::TooltipLine::new(
                                format!("Performance Impact: {impact}"),
                                IMPACT,
                            ),
                        );
                    }
                    common::push_tooltip_lines(&mut elements, cursor, sw, sh, px(1.0), tip);
                }
            } else {
                let pad = px(4.0);
                let line_h = px(10.0);
                let mut lines: Vec<(String, [f32; 4])> = Vec::new();
                let push_wrapped = |lines: &mut Vec<(String, [f32; 4])>, s: &str, color| {
                    for line in wrap(s, panel_w - 2.0 * pad, &text_w) {
                        lines.push((line, color));
                    }
                };
                if let Some((opt, _)) = hovered_opt {
                    let (name, _) = split_label(&opt.label);
                    push_wrapped(&mut lines, name.trim_end_matches('.'), ACCENT);
                    lines.push((String::new(), WHITE));
                    push_wrapped(&mut lines, &opt.description, WHITE);
                    if let Some(impact) = opt.impact {
                        lines.push((String::new(), WHITE));
                        lines.push((format!("Performance Impact: {impact}"), IMPACT));
                    }
                    // Eternal: only for settings that are greyed out, not
                    // read-only info rows (no impact line) or ones whose
                    // description already says why.
                    let explained = ["only", "not available", "can't", "needs", "requires"]
                        .iter()
                        .any(|w| opt.description.to_ascii_lowercase().contains(w));
                    if !opt.enabled && opt.impact.is_some() && !explained {
                        lines.push((String::new(), WHITE));
                        lines.push(("Not available here.".to_owned(), IMPACT));
                    }
                } else if let Some((tip, _)) = &profile_tip {
                    push_wrapped(&mut lines, tip, WHITE);
                } else {
                    push_wrapped(
                        &mut lines,
                        &eternal_text::lang::ui_str(self.video_tab.name()),
                        ACCENT,
                    );
                    lines.push((String::new(), WHITE));
                    push_wrapped(&mut lines, tab_description(self.video_tab), DIM);
                    lines.push((String::new(), WHITE));
                    push_wrapped(&mut lines, "Point at a setting to read about it.", DIM);
                }
                let panel_y = px(TOP + SECTION_TITLE_H + 4.0);
                let panel_h =
                    (lines.len() as f32 * line_h + 2.0 * pad - px(2.0)).min(bottom - panel_y);
                rect(&mut elements, [panel_x, panel_y, panel_w, panel_h], PANEL);
                rect(
                    &mut elements,
                    [panel_x, panel_y, panel_w, px(1.0)],
                    self.video_tab.color(),
                );
                for (i, (line, color)) in lines.iter().enumerate() {
                    let ly = panel_y + pad + i as f32 * line_h;
                    if ly + line_h > panel_y + panel_h + px(2.0) {
                        break;
                    }
                    // Eternal: the last line that fits says more was cut.
                    let cut =
                        ly + 2.0 * line_h > panel_y + panel_h + px(2.0) && i + 1 < lines.len();
                    if cut {
                        let shown = layout_ellipsis(line, panel_w - 2.0 * pad, &text_w);
                        text(&mut elements, panel_x + pad, ly, &shown, *color);
                        break;
                    }
                    text(&mut elements, panel_x + pad, ly, line, *color);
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
        crate::ui::harness_buttons::note("Done", done);
        let done_hovered = common::hit_test(cursor, done);
        any_hovered |= done_hovered;
        rect(
            &mut elements,
            done,
            if done_hovered { ROW_HOVERED } else { ROW },
        );
        let done_label = eternal_text::lang::ui("Done");
        text(
            &mut elements,
            done[0] + (done[2] - text_w(done_label)) / 2.0,
            text_y(done[1], done[3]),
            done_label,
            WHITE,
        );

        // Eternal: the Plugins and Zoom tabs' rows have handlers of their own.
        let plugins = matches!(self.video_tab, VideoTab::Plugins | VideoTab::Zoom);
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
            } else if self.apply_discord_click(&label, key_bindings)
                || self.apply_telemetry_click(&label, key_bindings)
                || self.apply_friends_service_click(&label, key_bindings)
            {
            } else if label == settings_tabs::KEY_BINDS {
                self.set_screen(Screen::OptionsKeybinds, key_bindings);
            } else if !self.open_settings_page(&label, key_bindings) {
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
