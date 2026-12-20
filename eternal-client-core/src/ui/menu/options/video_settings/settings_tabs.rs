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

use eternal_input::zoom::{Overlay, Settings, Transition, ZoomMode};

use super::*;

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
/// Eternal: Settings > Friends' row.
pub const FRIENDS_SERVICE: &str = "Friends Service:";
/// Eternal: Settings > Telemetry's id row.
pub const TELEMETRY_NEW_ID: &str = "New Anonymous ID";

/// Eternal: the anonymous id's first characters, read once rather than
/// from disk every frame the Telemetry page is built.
static SHOWN_ID: parking_lot::Mutex<Option<String>> = parking_lot::Mutex::new(None);

fn shown_install_id() -> String {
    SHOWN_ID
        .lock()
        .get_or_insert_with(|| {
            eternal_client_services::telemetry::install_id().map_or_else(
                || "(none yet)".into(),
                |id| format!("{}…", &id[..8.min(id.len())]),
            )
        })
        .clone()
}

fn header(text: impl Into<String>) -> Opt {
    Opt {
        label: text.into(),
        control: Control::Header,
        enabled: true,
        description: String::new(),
        impact: None,
        cycles: false,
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
                self.toggle_row(&toggles::INVERT_MOUSE_X),
                self.toggle_row(&toggles::INVERT_MOUSE_Y),
            ],
            vec![
                header("Movement"),
                self.toggle_row(&toggles::TOGGLE_CROUCH),
                self.toggle_row(&toggles::TOGGLE_SPRINT),
                self.toggle_row(&toggles::ALWAYS_SPRINT),
                self.toggle_row(&toggles::AUTO_JUMP),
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
                self.toggle_row(&toggles::TOGGLE_ATTACK),
                self.toggle_row(&toggles::TOGGLE_USE),
                self.toggle_row(&toggles::INSTA_PLACE),
                self.toggle_row(&toggles::OPERATOR_ITEMS_TAB),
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
                self.toggle_row(&toggles::MT_RMB_DRAG),
                self.toggle_row(&toggles::MT_LMB_DRAG),
                self.toggle_row(&toggles::MT_SHIFT_DRAG),
                self.toggle_row(&toggles::MT_WHEEL),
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
                self.toggle_row(&toggles::MT_LAST_FIRST),
                self.toggle_row(&toggles::MT_ALT_DROP),
                self.toggle_row(&toggles::MT_HYPIXEL),
            ],
            // Eternal: the lectern and chiseled bookshelf tooltip.
            vec![header("Books"), self.toggle_row(&toggles::BOOK_TOOLTIP)],
            // Eternal: InvMove (`app/input/inv_move.rs`).
            vec![
                header("Inventory Movement"),
                self.toggle_row(&toggles::INV_MOVE),
                self.toggle_row(&toggles::INV_MOVE_SNEAK),
                self.toggle_row(&toggles::INV_MOVE_HYPIXEL),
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
                self.toggle_row(&toggles::COLORS),
                self.toggle_row(&toggles::LINKS),
                self.toggle_row(&toggles::LINKS_PROMPT),
                self.toggle_row(&toggles::AUTO_SUGGESTIONS),
                self.toggle_row(&toggles::ONLY_SECURE),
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
                self.toggle_row(&toggles::SAVE_DRAFTS),
                self.toggle_row(&toggles::STACK_REPEATS),
                self.toggle_row(&toggles::TIMESTAMPS),
                self.toggle_row(&toggles::HEADS),
                self.toggle_row(&toggles::MENTION_HIGHLIGHT),
                self.toggle_row(&toggles::MENTION_SOUND),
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
                self.toggle_row(&toggles::VIEW_BOBBING),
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
                self.toggle_row(&toggles::LOW_HEALTH_WARNING),
            ],
            vec![header("Sound"), self.toggle_row(&toggles::SHOW_SUBTITLES)],
            vec![
                header("Text"),
                self.toggle_row(&toggles::FORCE_UNICODE_FONT),
                self.toggle_row(&toggles::JAPANESE_GLYPH_VARIANTS),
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
            .join(eternal_input::zoom::SETTINGS_FILE)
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

    /// The Zoom tab: Zoom's settings (`eternal_input::zoom`).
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

    /// Eternal: Settings > Friends: the service, cycled Eternal Friends,
    /// Microsoft, Off.
    pub(super) fn friends_service_groups(&self) -> Vec<Vec<Opt>> {
        use crate::friends::FriendsBackend;
        let (name, what) = match self.friends_backend {
            FriendsBackend::Eternal => (
                "Eternal Friends",
                "Eternal Friends: friends, chats and group chats, and sharing your \
                 singleplayer world with them.",
            ),
            FriendsBackend::Mojang => (
                "Microsoft",
                "Microsoft's friends service, as vanilla: friends and requests only.",
            ),
            FriendsBackend::Disabled => (
                "Off",
                "No friends service: no requests and nobody sees you online.",
            ),
        };
        let mut opt = button(format!("{FRIENDS_SERVICE} {name}"), what, "Low").cycling();
        opt.impact = None;
        vec![vec![header("Service"), opt]]
    }

    /// Eternal: a click on Settings > Friends' row: the next service, live.
    /// The old service's lists, chats and connection go; the new one loads.
    pub fn apply_friends_service_click(&mut self, label: &str, key_bindings: &KeyBindings) -> bool {
        use crate::friends::FriendsBackend;
        if !label.starts_with(FRIENDS_SERVICE) {
            return false;
        }
        self.friends_backend = match self.friends_backend {
            FriendsBackend::Eternal => FriendsBackend::Mojang,
            FriendsBackend::Mojang => FriendsBackend::Disabled,
            FriendsBackend::Disabled => FriendsBackend::Eternal,
        };
        *self.friends_data.write() = crate::ui::friends::FriendsState::Idle;
        crate::friends::chat::reset();
        self.friends_ui.reset();
        self.save_settings(key_bindings);
        // Stops Eternal Friends' connection when leaving it, starts it
        // when coming back.
        self.refresh_friends_now();
        true
    }

    /// Eternal: Settings > Telemetry: the three parts the first start
    /// asked about, and a fresh anonymous id.
    pub(super) fn telemetry_groups(&self) -> Vec<Vec<Opt>> {
        use crate::ui::menu::telemetry_consent::{NEVER_SENT, PARTS, is_on};
        let mut parts = vec![header("Send")];
        for (label, what) in PARTS {
            let mut opt = button(
                format!("{label} {}", on_off(is_on(&self.telemetry, label))),
                what,
                "Low",
            );
            opt.impact = None;
            parts.push(opt);
        }
        let mut reset = button(
            TELEMETRY_NEW_ID,
            &format!(
                "Reports carry a random id, not your account. A new one starts afresh. \
                 Yours now begins {}. {NEVER_SENT}",
                shown_install_id()
            ),
            "Low",
        );
        reset.impact = None;
        vec![parts, vec![header("Anonymous ID"), reset]]
    }

    /// Eternal: a click on one of Settings > Telemetry's rows. True when it
    /// was one.
    pub fn apply_telemetry_click(&mut self, label: &str, key_bindings: &KeyBindings) -> bool {
        if label == TELEMETRY_NEW_ID {
            eternal_client_services::telemetry::reset_install_id();
            // Eternal: made at once so the row shows the change.
            *SHOWN_ID.lock() = None;
            shown_install_id();
            return true;
        }
        if !crate::ui::menu::telemetry_consent::flip(&mut self.telemetry, label) {
            return false;
        }
        self.telemetry.asked = true;
        eternal_client_services::telemetry::set_options(&self.telemetry);
        self.save_settings(key_bindings);
        true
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
