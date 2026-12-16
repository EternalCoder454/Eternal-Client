//! Eternal: Settings' Controls, Chat, Accessibility and Plugins tabs, which
//! were screens of their own (Controls with Mouse Settings, Chat Settings,
//! Accessibility Settings, and Plugins with Zoom's settings). The rows keep
//! the labels the old screens used, so `apply_option_click` and
//! `apply_slider` still drive them; only the plugin rows and Zoom's go
//! through [`MainMenu::apply_plugin_click`] and
//! [`MainMenu::apply_plugin_slider`].
//!
//! The options those screens drew but never did anything (High Contrast,
//! Glint Speed and the like) are left out.

use super::*;
use crate::zoom::{Overlay, Settings, Transition, ZoomMode};

/// Opens Key Binds from a row.
pub const KEY_BINDS: &str = "Key Binds...";
const OPEN_PLUGINS_FOLDER: &str = "Open Plugins Folder";
const RESET_ZOOM: &str = "Reset Zoom Settings";

const ZOOM_MODE: &str = "Zoom Mode:";
const ZOOM_IN_CURVE: &str = "Zoom In Curve:";
const ZOOM_IN_TIME: &str = "Zoom In Time:";
const ZOOM_OUT_CURVE: &str = "Zoom Out Curve:";
const ZOOM_OUT_TIME: &str = "Zoom Out Time:";
const REDUCE_SENSITIVITY: &str = "Reduce Sensitivity:";
const SENSITIVITY_SCALE: &str = "Sensitivity Scale:";
const SENSITIVITY_FLOOR: &str = "Sensitivity Floor:";
const CINEMATIC_CAMERA: &str = "Cinematic Camera:";
const CINEMATIC_SPEED: &str = "Cinematic Speed:";
const HIDE_CROSSHAIR: &str = "Hide Crosshair:";
const REDUCE_BOBBING: &str = "Reduce View Bobbing:";
const ZOOM_HANDS: &str = "Zoom Hands:";
const ZOOM_OVERLAY: &str = "Zoom Overlay:";
const ZOOM_SCROLLING: &str = "Zoom Scrolling:";
const MIDDLE_CLICK_RESETS: &str = "Middle-Click Resets:";
const FORGET_ZOOM: &str = "Forget Zoom Level:";
const SCROLL_CURVE: &str = "Scroll Curve:";
const DEFAULT_ZOOM: &str = "Default Zoom:";
const MAXIMUM_ZOOM: &str = "Maximum Zoom:";
const STEPS_PER_DOUBLING: &str = "Steps per Doubling:";

/// Transition lengths, in ticks, the sliders reach.
const MAX_TICKS: u32 = 40;
const SENSITIVITY_RANGE: (f32, f32) = (0.1, 4.0);
const FLOOR_RANGE: (f32, f32) = (0.0, 1.0);
const CINEMATIC_RANGE: (f32, f32) = (0.25, 16.0);
const MAX_RESOLUTION: u32 = 20;
const MAX_STEP_LIMIT: u32 = 100;

/// The next of `all` after `current`, wrapping.
fn next<T: Copy + PartialEq>(all: &[T], current: T) -> T {
    let i = all.iter().position(|&v| v == current).unwrap_or(0);
    all[(i + 1) % all.len()]
}

fn seconds(ticks: u32) -> String {
    if ticks == 0 {
        "Instant".to_owned()
    } else {
        format!("{:.2} s", ticks as f32 / 20.0)
    }
}

fn zoom_text(settings: &Settings, step: u32) -> String {
    let zoom = settings.divisor(step);
    if zoom >= 10.0 {
        format!("{zoom:.0}x")
    } else {
        format!("{zoom:.1}x")
    }
}

fn frac(value: f32, (lo, hi): (f32, f32)) -> f32 {
    ((value - lo) / (hi - lo)).clamp(0.0, 1.0)
}

fn unfrac(frac: f32, (lo, hi): (f32, f32)) -> f32 {
    lo + (hi - lo) * frac.clamp(0.0, 1.0)
}

/// Steps from a slider over `0..=max`.
fn steps(frac: f32, max: u32) -> u32 {
    (frac.clamp(0.0, 1.0) * max as f32).round() as u32
}

/// A row with no performance impact to show.
fn setting(label: impl Into<String>, description: impl Into<String>) -> Opt {
    let mut opt = button(label, description, "Low");
    opt.impact = None;
    opt
}

fn setting_slider(
    prefix: &'static str,
    label: impl Into<String>,
    value: f32,
    description: impl Into<String>,
) -> Opt {
    let mut opt = slider(prefix, label, value, description, "Low");
    opt.impact = None;
    opt
}

/// A group's heading.
/// Eternal: Settings > Discord's rows.
pub const DISCORD_PRESENCE: &str = "Rich Presence:";
pub const DISCORD_STATUS: &str = "Show Status:";
pub const DISCORD_SERVER: &str = "Show Server Name:";
pub const DISCORD_WORLD: &str = "Show World Name:";
pub const DISCORD_TIME: &str = "Show Play Time:";
pub const DISCORD_VERSION: &str = "Show Minecraft Version:";

fn header(text: impl Into<String>) -> Opt {
    Opt {
        label: text.into(),
        control: Control::Header,
        enabled: true,
        description: String::new(),
        impact: None,
    }
}

/// The label a plugin's row shows, before its `ON`/`OFF`; its version is
/// in the description.
fn plugin_name(plugin: &crate::plugins::PluginEntry) -> String {
    plugin.name.clone()
}

impl MainMenu {
    pub fn controls_groups(&self) -> Vec<Vec<Opt>> {
        let o = self.controls;
        let sensitivity = if self.sensitivity <= 0.0 {
            "Sensitivity: *yawn*".to_string()
        } else if self.sensitivity >= 1.0 {
            "Sensitivity: HYPERSPEED!!!".to_string()
        } else {
            format!("Sensitivity: {}%", (self.sensitivity * 200.0) as u32)
        };
        let sprint_window = if o.sprint_window == 0 {
            format!("{SPRINT_WINDOW} {}", on_off(false))
        } else {
            format!("{SPRINT_WINDOW} {}", o.sprint_window)
        };
        let delay_frac = |ms: u16| {
            f32::from(ms.saturating_sub(SORT_DELAY_MIN))
                / f32::from(SORT_DELAY_MAX - SORT_DELAY_MIN)
        };
        vec![
            vec![
                header("Mouse and Keys"),
                setting(
                    KEY_BINDS,
                    "Change which key or mouse button does what, plugins' keys included.",
                ),
                setting_slider(
                    "Sensitivity:",
                    sensitivity,
                    self.sensitivity,
                    "How far the view turns as the mouse moves.",
                ),
                setting(
                    format!("{INVERT_MOUSE_X} {}", on_off(self.invert_mouse_x)),
                    "Turns the view the other way when the mouse moves sideways.",
                ),
                setting(
                    format!("{INVERT_MOUSE_Y} {}", on_off(self.invert_mouse_y)),
                    "Looks down when the mouse moves up, and up when it moves down.",
                ),
            ],
            vec![
                header("Movement"),
                setting(
                    format!("{SNEAK} {}", hold_or_toggle(o.toggle_crouch)),
                    "Hold: sneak while the key is held. Toggle: each press starts or stops \
                     sneaking.",
                ),
                setting(
                    format!("{SPRINT} {}", hold_or_toggle(o.toggle_sprint)),
                    "Hold: sprint while the key is held. Toggle: each press starts or stops \
                     sprinting.",
                ),
                setting(
                    self.always_sprint_label(),
                    "Sprints whenever you walk forward, as if the sprint key were held.",
                ),
                setting(
                    format!("{AUTO_JUMP} {}", on_off(o.auto_jump)),
                    "Jumps up single blocks in your way as you walk into them.",
                ),
                setting_slider(
                    SPRINT_WINDOW,
                    sprint_window,
                    f32::from(o.sprint_window) / f32::from(MAX_SPRINT_WINDOW),
                    "Time window in ticks where double-tapping the forward key activates \
                     sprint.",
                ),
            ],
            vec![
                header("Actions"),
                setting(
                    format!("{ATTACK} {}", hold_or_toggle(o.toggle_attack)),
                    "Hold: attack and mine while the key is held. Toggle: each press starts \
                     or stops.",
                ),
                setting(
                    format!("{USE} {}", hold_or_toggle(o.toggle_use)),
                    "Hold: use items and place blocks while the key is held. Toggle: each \
                     press starts or stops.",
                ),
                setting(
                    format!("{OPERATOR_ITEMS_TAB} {}", on_off(o.operator_items_tab)),
                    "Shows the Operator Utilities tab in the creative inventory, for players \
                     with the permission to use its items.",
                ),
            ],
            vec![
                header("Inventory Sorting"),
                setting_slider(
                    SORT_DELAY,
                    format!("{SORT_DELAY} {} ms", o.sort_delay_ms),
                    delay_frac(o.sort_delay_ms),
                    "The shortest wait between an inventory sort's clicks (middle-click a \
                     slot to sort). Each click waits a random time between Min and Max.",
                ),
                setting_slider(
                    SORT_DELAY_TOP,
                    format!("{SORT_DELAY_TOP} {} ms", o.sort_delay_max_ms),
                    delay_frac(o.sort_delay_max_ms),
                    "The longest wait between an inventory sort's clicks. Each click waits a \
                     random time between Min and Max, as a player's clicks would.",
                ),
            ],
            // Eternal: Mouse Tweaks and More Mouse Tweaks.
            vec![
                header("Mouse Tweaks"),
                setting(
                    format!("{MT_RMB} {}", on_off(o.mt_rmb_drag)),
                    "Drag with the right button while carrying an item to put one into each \
                     slot you pass over, once per slot, including slots already holding it.",
                ),
                setting(
                    format!("{MT_LMB} {}", on_off(o.mt_lmb_drag)),
                    "Drag with the left button while carrying an item to pick up the matching \
                     stacks you pass over, when they fit. Replaces vanilla's left-drag spread.",
                ),
                setting(
                    format!("{MT_SHIFT} {}", on_off(o.mt_shift_drag)),
                    "Hold Shift and drag across slots to shift-click each one.",
                ),
                setting(
                    format!("{MT_WHEEL} {}", on_off(o.mt_wheel)),
                    "Scroll over a stack to move one item between a chest and your \
                     inventory (or your main rows and hotbar). Needs an empty cursor.",
                ),
                setting(
                    format!(
                        "{MT_WHEEL_DIRECTION} {}",
                        crate::ui::mouse_tweaks::WheelDirection::from_index(o.mt_wheel_direction)
                            .label()
                    ),
                    "Normal: down moves an item out of the slot, up pulls one in. Inverted \
                     swaps them. Position-Aware: up moves toward the other inventory when \
                     it is above the slot, and pulls from it when it is below.",
                ),
                setting(
                    format!(
                        "{MT_SEARCH} {}",
                        if o.mt_last_first {
                            "Last to First"
                        } else {
                            "First to Last"
                        }
                    ),
                    "Which end of the other inventory the wheel looks at first.",
                ),
                setting(
                    format!("{MT_ALT} {}", on_off(o.mt_alt_drop)),
                    "More Mouse Tweaks: Alt + left-click drops a stack, and dragging with Alt \
                     held drops each stack you pass over.",
                ),
                setting(
                    format!("{MT_HYPIXEL} {}", on_off(o.mt_hypixel)),
                    "The tweaks work on Hypixel too. Off by default: Hypixel does not list \
                     Mouse Tweaks as allowed, and it sends several clicks for one mouse \
                     action. Turn it on at your own risk.",
                ),
            ],
            // Eternal: the lectern and chiseled bookshelf tooltip.
            vec![
                header("Books"),
                setting(
                    format!("{BOOK_TOOLTIP} {}", on_off(o.book_tooltip)),
                    "Shows the book's title and author near the crosshair when you look at \
                     a lectern's book or a slot of a chiseled bookshelf. A lectern's book is \
                     known once you have opened it.",
                ),
            ],
            // Eternal: InvMove (`app/input/inv_move.rs`).
            vec![
                header("Inventory Movement"),
                setting(
                    format!("{INV_MOVE} {}", on_off(o.inv_move)),
                    "Keeps the movement keys working while an inventory or container is \
                     open: walk, strafe, jump and sprint. Typing in a text field, chat and \
                     menus still stop you, and the mouse stays with the screen.",
                ),
                setting(
                    format!("{INV_MOVE_SNEAK} {}", on_off(o.inv_move_sneak)),
                    "Lets the sneak key sneak in inventories too. Off by default, since \
                     shift-clicking items would also sneak.",
                ),
                setting(
                    format!("{INV_MOVE_HYPIXEL} {}", on_off(o.inv_move_hypixel)),
                    "Lets you move in inventories on Hypixel (hypixel.net). Anticheats \
                     commonly flag moving while clicking in an inventory, so it is off \
                     there by default. Turn it on at your own risk.",
                ),
            ],
        ]
    }

    pub fn chat_groups(&self) -> Vec<Vec<Opt>> {
        let o = self.chat_options;
        vec![
            vec![
                header("Chat"),
                setting(
                    format!("{CHAT_VISIBILITY} {}", o.visibility.label()),
                    "Which messages show: all of them, only commands' replies, or none.",
                ),
                setting(
                    format!("{CHAT_COLORS} {}", on_off(o.colors)),
                    "Shows the colours and formatting in messages.",
                ),
                setting(
                    format!("{CHAT_LINKS} {}", on_off(o.links)),
                    "Makes web links in messages clickable.",
                ),
                setting(
                    format!("{CHAT_LINKS_PROMPT} {}", on_off(o.links_prompt)),
                    "Asks before a clicked link opens in the browser.",
                ),
                setting(
                    format!("{AUTO_SUGGESTIONS} {}", on_off(o.auto_suggestions)),
                    "Suggests commands and their arguments as you type them.",
                ),
                setting(
                    format!("{ONLY_SHOW_SECURE_CHAT} {}", on_off(o.only_secure)),
                    "Only display messages from other players that can be verified to have \
                     been sent by that player, and have not been modified.",
                ),
            ],
            vec![
                header("Look"),
                setting_slider(
                    CHAT_OPACITY,
                    chat_opacity_label(o.opacity),
                    o.opacity,
                    "How solid the chat's text is.",
                ),
                setting_slider(
                    TEXT_BACKGROUND_OPACITY,
                    percent_label(TEXT_BACKGROUND_OPACITY, o.text_background_opacity.into()),
                    o.text_background_opacity,
                    "How dark the box behind chat and other text is.",
                ),
                setting_slider(
                    CHAT_SCALE,
                    chat_scale_label(o.scale),
                    o.scale,
                    "The size of the chat's text.",
                ),
                setting_slider(
                    CHAT_LINE_SPACING,
                    percent_label(CHAT_LINE_SPACING, o.line_spacing.into()),
                    o.line_spacing,
                    "Extra room between the chat's lines.",
                ),
                setting_slider(
                    CHAT_WIDTH,
                    format!("{CHAT_WIDTH} {}px", o.width_px() as i32),
                    o.width,
                    "How wide the chat is.",
                ),
                setting_slider(
                    CHAT_HEIGHT_FOCUSED,
                    format!("{CHAT_HEIGHT_FOCUSED} {}px", o.height_px(true) as i32),
                    o.height_focused,
                    "How tall the chat is while it's open.",
                ),
                setting_slider(
                    CHAT_HEIGHT_UNFOCUSED,
                    format!("{CHAT_HEIGHT_UNFOCUSED} {}px", o.height_px(false) as i32),
                    o.height_unfocused,
                    "How tall the chat is while you play.",
                ),
                setting_slider(
                    CHAT_DELAY,
                    chat_delay_label(o.delay_secs),
                    chat_delay_slider(o.delay_secs),
                    "Waits this long before each new message shows, so fast chat is \
                     readable.",
                ),
            ],
            vec![
                header("Extras"),
                setting(
                    format!("{SAVE_CHAT_DRAFTS} {}", on_off(o.save_drafts)),
                    "Unsent messages will be saved and can be sent the next time chat is \
                     opened.",
                ),
                setting(
                    format!("{STACK_REPEATS} {}", on_off(o.stack_repeats)),
                    "A message sent again in a row shows once, with a count beside it.",
                ),
                setting(
                    format!("{TIMESTAMPS} {}", on_off(o.timestamps)),
                    "Shows the time each message came in beside it.",
                ),
                setting(
                    format!("{CHAT_HEADS} {}", on_off(o.heads)),
                    "Shows the sender's face beside their messages.",
                ),
                setting(
                    format!("{MENTION_HIGHLIGHT} {}", on_off(o.mention_highlight)),
                    "Tints the background of a message that names you.",
                ),
                setting(
                    format!("{MENTION_SOUND} {}", on_off(o.mention_sound)),
                    "Plays a quiet ping when a message names you.",
                ),
            ],
        ]
    }

    pub fn accessibility_groups(&self) -> Vec<Vec<Opt>> {
        let fov_effects = if self.fov_effect_scale <= 0.0 {
            "FOV Effects: OFF".to_string()
        } else {
            format!("FOV Effects: {}%", (self.fov_effect() * 100.0).round())
        };
        let damage_tilt = if self.damage_tilt_strength <= 0.0 {
            "Damage Tilt: OFF".to_string()
        } else {
            format!(
                "Damage Tilt: {}%",
                (self.damage_tilt_strength * 100.0).round()
            )
        };
        vec![
            vec![
                header("Motion"),
                setting(self.view_bobbing_label(), "Sways the view as you walk."),
                setting_slider(
                    "FOV Effects:",
                    fov_effects,
                    self.fov_effect_scale,
                    "How much sprinting, speed effects and bows widen or narrow the view.",
                ),
                setting_slider(
                    "Damage Tilt:",
                    damage_tilt,
                    self.damage_tilt_strength,
                    "How much the view shakes when you're hurt.",
                ),
            ],
            vec![
                header("Warnings"),
                setting(
                    format!("Low Health Warning: {}", on_off(self.low_health_warning)),
                    "Pulses a subtle red edge around the screen when your health is below 20%.",
                ),
            ],
            vec![
                header("Sound"),
                setting(
                    self.show_subtitles_label(),
                    "Shows captions for the sounds around you and where they come from.",
                ),
            ],
            vec![
                header("Text"),
                setting(
                    format!("{FORCE_UNICODE_FONT} {}", on_off(self.force_unicode_font)),
                    "Draws all text in the smoother Unicode font instead of the blocky \
                     default one.",
                ),
                setting(
                    format!(
                        "{JAPANESE_GLYPH_VARIANTS} {}",
                        on_off(self.japanese_glyph_variants)
                    ),
                    "Uses Japanese variants of CJK characters in the default font.",
                ),
            ],
        ]
    }

    /// The Zoom settings as saved, loaded the first time they're needed.
    fn zoom_settings_now(&mut self) -> Settings {
        let path = self.zoom_settings_path();
        self.zoom_settings
            .get_or_insert_with(|| Settings::load(&path))
            .clone()
    }

    fn zoom_settings_path(&self) -> std::path::PathBuf {
        self.plugins_dir
            .parent()
            .unwrap_or(&self.plugins_dir)
            .join("config")
            .join(crate::zoom::SETTINGS_FILE)
    }

    /// Saves `changed` if it differs from what's loaded, and hands it to
    /// the game (`take_zoom_settings`), so it applies at once.
    fn store_zoom_settings(&mut self, changed: Settings) {
        if self.zoom_settings.as_ref() == Some(&changed) {
            return;
        }
        if let Err(error) = changed.save(&self.zoom_settings_path()) {
            tracing::warn!("Couldn't save the zoom settings: {error}");
        }
        self.zoom_settings_changed = Some(changed.clone());
        self.zoom_settings = Some(changed);
    }

    /// Whether a plugin's switch is on, counting one queued but not yet
    /// applied.
    fn plugin_on(&self, plugin: &crate::plugins::PluginEntry) -> bool {
        self.plugin_toggles
            .iter()
            .rev()
            .find(|(key, _)| *key == plugin.key)
            .map_or(plugin.enabled, |&(_, on)| on)
    }

    pub fn plugin_groups(&mut self) -> Vec<Vec<Opt>> {
        let mut plugins = vec![header("Plugins")];
        for plugin in &self.plugin_entries {
            let source = if plugin.builtin {
                "Built in.".to_owned()
            } else {
                format!("From plugins/{}.", plugin.key)
            };
            let version = if plugin.version.is_empty() {
                String::new()
            } else {
                format!(" Version {}.", plugin.version)
            };
            let mut description = format!("Turns this plugin on or off. {source}{version}");
            if let Some(problem) = &plugin.problem {
                description = format!("{description}\n\n{problem}");
            }
            plugins.push(setting(
                format!(
                    "{}: {}",
                    plugin_name(plugin),
                    on_off(self.plugin_on(plugin))
                ),
                description,
            ));
        }
        if self.plugin_entries.is_empty() {
            let mut none = setting("No plugins found", "Put plugins in the plugins folder.");
            none.enabled = false;
            plugins.push(none);
        }
        plugins.push(setting(
            OPEN_PLUGINS_FOLDER,
            "Opens the folder plugins load from. New ones load the next time the game \
             starts.",
        ));

        vec![plugins]
    }

    /// The Zoom tab: Zoom's settings (`crate::zoom`).
    pub fn zoom_groups(&mut self) -> Vec<Vec<Opt>> {
        let s = self.zoom_settings_now();
        let zoom = vec![
            header("Zoom"),
            setting(
                format!("{ZOOM_MODE} {}", s.zoom_mode.label()),
                "Hold: zoomed while the key is held. Toggle: each press zooms in or out. \
                 Persistent: always zoomed; hold the key to scroll.",
            ),
            setting(
                format!("{ZOOM_IN_CURVE} {}", s.start_transition.label()),
                "How the view eases in.",
            ),
            setting_slider(
                ZOOM_IN_TIME,
                format!("{ZOOM_IN_TIME} {}", seconds(s.start_transition_ticks)),
                s.start_transition_ticks as f32 / MAX_TICKS as f32,
                "How long zooming in takes.",
            ),
            setting(
                format!("{ZOOM_OUT_CURVE} {}", s.end_transition.label()),
                "How the view eases back out.",
            ),
            setting_slider(
                ZOOM_OUT_TIME,
                format!("{ZOOM_OUT_TIME} {}", seconds(s.end_transition_ticks)),
                s.end_transition_ticks as f32 / MAX_TICKS as f32,
                "How long zooming out takes.",
            ),
            setting(
                KEY_BINDS,
                "Zoom's keys are in Key Binds, under Zoom. Hold C to zoom by default.",
            ),
        ];
        let look = vec![
            header("Zoom: Mouse"),
            setting(
                format!("{REDUCE_SENSITIVITY} {}", on_off(s.reduce_sensitivity)),
                "Slows mouse look as far as the view is zoomed.",
            ),
            setting_slider(
                SENSITIVITY_SCALE,
                format!("{SENSITIVITY_SCALE} {:.2}x", s.sensitivity_scale),
                frac(s.sensitivity_scale, SENSITIVITY_RANGE),
                "Multiplies the slowed look speed: above 1 turns faster while zoomed.",
            ),
            setting_slider(
                SENSITIVITY_FLOOR,
                format!("{SENSITIVITY_FLOOR} {:.0}%", s.sensitivity_floor * 100.0),
                frac(s.sensitivity_floor, FLOOR_RANGE),
                "The least mouse look slows to, at the farthest zoom.",
            ),
            setting(
                format!("{CINEMATIC_CAMERA} {}", on_off(s.cinematic_camera)),
                "Smooth, drifting mouse look while zoomed.",
            ),
            setting_slider(
                CINEMATIC_SPEED,
                format!("{CINEMATIC_SPEED} {:.2}x", s.cinematic_camera_speed),
                frac(s.cinematic_camera_speed, CINEMATIC_RANGE),
                "How quickly the cinematic camera catches up.",
            ),
        ];
        let appearance = vec![
            header("Zoom: Appearance"),
            setting(
                format!("{HIDE_CROSSHAIR} {}", on_off(s.hide_crosshair)),
                "Hides the crosshair while zoomed.",
            ),
            setting(
                format!("{REDUCE_BOBBING} {}", on_off(s.reduce_view_bobbing)),
                "Shrinks view bobbing with the zoom.",
            ),
            setting(
                format!("{ZOOM_HANDS} {}", on_off(s.zoom_hands)),
                "Zooms the held items with the world.",
            ),
            setting(
                format!("{ZOOM_OVERLAY} {}", s.zoom_overlay.label()),
                "Darkens the screen's edges while zoomed.",
            ),
        ];
        let scrolling = vec![
            header("Zoom: Scrolling"),
            setting(
                format!("{ZOOM_SCROLLING} {}", on_off(s.zoom_scrolling)),
                "The mouse wheel zooms further or back while zoomed.",
            ),
            setting(
                format!("{MIDDLE_CLICK_RESETS} {}", on_off(s.reset_zoom_with_mouse)),
                "Middle-click returns to the default zoom while zoomed.",
            ),
            setting(
                format!("{FORGET_ZOOM} {}", on_off(s.forget_scroll_step)),
                "Each zoom starts at the default zoom, not where the last one ended.",
            ),
            setting(
                format!("{SCROLL_CURVE} {}", s.scroll_transition.label()),
                "How a scroll eases to its new zoom.",
            ),
            setting_slider(
                DEFAULT_ZOOM,
                format!("{DEFAULT_ZOOM} {}", zoom_text(&s, s.default_scroll_step)),
                s.default_scroll_step as f32 / s.scroll_step_limit.max(1) as f32,
                "The zoom each press starts at.",
            ),
            setting_slider(
                MAXIMUM_ZOOM,
                format!("{MAXIMUM_ZOOM} {}", zoom_text(&s, s.scroll_step_limit)),
                s.scroll_step_limit as f32 / MAX_STEP_LIMIT as f32,
                "As far as scrolling zooms in.",
            ),
            setting_slider(
                STEPS_PER_DOUBLING,
                format!("{STEPS_PER_DOUBLING} {}", s.scroll_resolution),
                (s.scroll_resolution.max(1) - 1) as f32 / (MAX_RESOLUTION - 1) as f32,
                "Wheel notches to double the zoom: more is finer.",
            ),
        ];
        let mut reset = setting(RESET_ZOOM, "Puts every Zoom setting back to its default.");
        reset.enabled = s != Settings::default();
        vec![zoom, look, appearance, scrolling, vec![reset]]
    }

    /// A click on the Plugins tab.
    pub fn apply_plugin_click(&mut self, label: &str, key_bindings: &KeyBindings) {
        if label == OPEN_PLUGINS_FOLDER {
            let _ = std::fs::create_dir_all(&self.plugins_dir);
            if let Err(error) = open::that_detached(&self.plugins_dir) {
                tracing::warn!("Couldn't open {}: {error}", self.plugins_dir.display());
            }
            return;
        }
        if label == KEY_BINDS {
            self.set_screen(Screen::OptionsKeybinds, key_bindings);
            return;
        }
        let toggled = self
            .plugin_entries
            .iter()
            .find(|plugin| {
                label
                    .strip_prefix(&plugin_name(plugin))
                    .is_some_and(|rest| rest.starts_with(": "))
            })
            .map(|plugin| (plugin.key.clone(), !self.plugin_on(plugin)));
        if let Some(toggle) = toggled {
            self.plugin_toggles.push(toggle);
            return;
        }
        let mut c = self.zoom_settings_now();
        let flips: [(&str, &mut bool); 8] = [
            (REDUCE_SENSITIVITY, &mut c.reduce_sensitivity),
            (CINEMATIC_CAMERA, &mut c.cinematic_camera),
            (HIDE_CROSSHAIR, &mut c.hide_crosshair),
            (REDUCE_BOBBING, &mut c.reduce_view_bobbing),
            (ZOOM_HANDS, &mut c.zoom_hands),
            (ZOOM_SCROLLING, &mut c.zoom_scrolling),
            (MIDDLE_CLICK_RESETS, &mut c.reset_zoom_with_mouse),
            (FORGET_ZOOM, &mut c.forget_scroll_step),
        ];
        if let Some((_, value)) = flips
            .into_iter()
            .find(|(prefix, _)| label.starts_with(prefix))
        {
            *value = !*value;
        } else if label.starts_with(ZOOM_MODE) {
            c.zoom_mode = next(&ZoomMode::ALL, c.zoom_mode);
        } else if label.starts_with(ZOOM_IN_CURVE) {
            c.start_transition = next(&Transition::ALL, c.start_transition);
        } else if label.starts_with(ZOOM_OUT_CURVE) {
            c.end_transition = next(&Transition::ALL, c.end_transition);
        } else if label.starts_with(SCROLL_CURVE) {
            c.scroll_transition = next(&Transition::ALL, c.scroll_transition);
        } else if label.starts_with(ZOOM_OVERLAY) {
            c.zoom_overlay = next(&Overlay::ALL, c.zoom_overlay);
        } else if label == RESET_ZOOM {
            c = Settings::default();
        }
        self.store_zoom_settings(c);
    }

    /// A slider dragged on the Plugins tab.
    pub fn apply_plugin_slider(&mut self, prefix: &str, f: f32) {
        let mut c = self.zoom_settings_now();
        match prefix {
            ZOOM_IN_TIME => c.start_transition_ticks = steps(f, MAX_TICKS),
            ZOOM_OUT_TIME => c.end_transition_ticks = steps(f, MAX_TICKS),
            SENSITIVITY_SCALE => {
                c.sensitivity_scale = (unfrac(f, SENSITIVITY_RANGE) * 20.0).round() / 20.0;
            }
            SENSITIVITY_FLOOR => {
                c.sensitivity_floor = (unfrac(f, FLOOR_RANGE) * 20.0).round() / 20.0;
            }
            CINEMATIC_SPEED => {
                c.cinematic_camera_speed = (unfrac(f, CINEMATIC_RANGE) * 4.0).round() / 4.0;
            }
            DEFAULT_ZOOM => c.default_scroll_step = steps(f, c.scroll_step_limit),
            MAXIMUM_ZOOM => {
                c.scroll_step_limit = steps(f, MAX_STEP_LIMIT);
                c.default_scroll_step = c.default_scroll_step.min(c.scroll_step_limit);
            }
            STEPS_PER_DOUBLING => c.scroll_resolution = 1 + steps(f, MAX_RESOLUTION - 1),
            _ => return,
        }
        self.store_zoom_settings(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_sliders_round_trip() {
        assert_eq!(next(&ZoomMode::ALL, ZoomMode::Persistent), ZoomMode::Hold);
        assert_eq!(steps(0.2, MAX_TICKS), 8);
        assert_eq!(seconds(8), "0.40 s");
        let f = frac(1.0, SENSITIVITY_RANGE);
        assert!((unfrac(f, SENSITIVITY_RANGE) - 1.0).abs() < 1e-6);
        assert_eq!(zoom_text(&Settings::default(), 4), "4.0x");
        assert_eq!(zoom_text(&Settings::default(), 12), "64x");
    }
}

impl MainMenu {
    /// Eternal: Settings > Discord.
    pub(super) fn discord_groups(&self) -> Vec<Vec<Opt>> {
        let d = &self.discord;
        let row = |label: &str, on: bool, description: &str, enabled: bool| {
            let mut opt = button(format!("{label} {}", on_off(on)), description, "Low");
            opt.impact = None;
            opt.enabled = enabled;
            opt
        };
        vec![
            vec![row(
                DISCORD_PRESENCE,
                d.enabled,
                "Shows Eternal Client on your Discord profile while you play. Off hides it \
                 entirely.",
                true,
            )],
            vec![
                header("Shown"),
                row(
                    DISCORD_STATUS,
                    d.show_status,
                    "Whether you're in the menus, in a singleplayer world or on a server.",
                    d.enabled,
                ),
                row(
                    DISCORD_SERVER,
                    d.show_server && d.show_status,
                    "The server's name from your server list. A bare IP address is never \
                     shown.",
                    d.enabled && d.show_status,
                ),
                row(
                    DISCORD_WORLD,
                    d.show_world && d.show_status,
                    "The name of the singleplayer world you're in.",
                    d.enabled && d.show_status,
                ),
                row(
                    DISCORD_TIME,
                    d.show_time,
                    "How long you've been in the current menu, world or server.",
                    d.enabled,
                ),
                row(
                    DISCORD_VERSION,
                    d.show_version,
                    "The Minecraft version after \"Playing Minecraft\".",
                    d.enabled,
                ),
            ],
        ]
    }

    /// Eternal: a click on one of Settings > Discord's rows. True when it
    /// was one.
    pub fn apply_discord_click(&mut self, label: &str, key_bindings: &KeyBindings) -> bool {
        let d = &mut self.discord;
        let flag = if label.starts_with(DISCORD_PRESENCE) {
            &mut d.enabled
        } else if label.starts_with(DISCORD_STATUS) {
            &mut d.show_status
        } else if label.starts_with(DISCORD_SERVER) {
            &mut d.show_server
        } else if label.starts_with(DISCORD_WORLD) {
            &mut d.show_world
        } else if label.starts_with(DISCORD_TIME) {
            &mut d.show_time
        } else if label.starts_with(DISCORD_VERSION) {
            &mut d.show_version
        } else {
            return false;
        };
        *flag = !*flag;
        self.save_settings(key_bindings);
        true
    }
}
