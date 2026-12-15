// Eternal: the shader pack settings screen, as OptiFine and Iris have one.
// The pack's own layout (`shaders.properties`), names and tooltips
// (`lang/en_US.lang`) come from `shaderpack::settings`; this draws its pages
// with the menu's buttons and sliders. A change applies at once: it saves
// `shaderpacks/<pack>.txt` and asks the renderer to rebuild the pack with the
// new defines (a slider waits for its release, so a drag compiles once).
// Right click resets one option. GPL-3.0-or-later.

use std::path::PathBuf;

use super::bg_load::BgLoad;
use super::{MainMenu, MainMenuResult, MenuAction, MenuInput, Screen};
use crate::app::input::key_bindings::KeyBindings;
use crate::renderer::pipelines::menu_overlay::MenuElement;
use crate::shaderpack::preprocess::{OptionValue, Overrides};
use crate::shaderpack::settings::{self, Entry, Settings};
use crate::ui::common::{self, WHITE};

/// The Shaders tab's button into this screen.
pub(super) const SHADER_SETTINGS: &str = "Shader Settings...";

const GOLD: [f32; 4] = [1.0, 0.85, 0.3, 1.0];
const GREY: [f32; 4] = [0.66, 0.66, 0.66, 1.0];
const RED: [f32; 4] = [1.0, 0.4, 0.4, 1.0];

type Loaded = Result<(Settings, Overrides), String>;

/// What the screen holds while it's open.
#[derive(Default)]
pub(super) struct ShaderSettingsUi {
    load: Option<BgLoad<Loaded>>,
    settings: Option<Settings>,
    pack: PathBuf,
    /// The pack's name for the header.
    pack_name: String,
    /// The values on screen, saved or not.
    values: Overrides,
    /// The values in the saved file.
    saved: Overrides,
    /// The pages open, the main one (`""`) first.
    stack: Vec<String>,
    error: Option<String>,
    active_slider: Option<String>,
    /// Set when changes are saved; the renderer takes it to rebuild the pack.
    reload: bool,
}

impl ShaderSettingsUi {
    fn page(&self) -> &str {
        self.stack.last().map_or("", String::as_str)
    }

    fn dirty(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|s| s.minimal(&self.values) != s.minimal(&self.saved))
    }

    /// Saves what's on screen and queues the pack's rebuild, if anything
    /// changed since the last save.
    fn apply(&mut self) {
        let Some(settings) = &self.settings else {
            return;
        };
        if !self.dirty() {
            return;
        }
        match settings::write_overrides(settings, &self.pack, &self.values) {
            Ok(()) => {
                tracing::info!(
                    "Shader settings saved to {}",
                    settings::overrides_path(&self.pack).display()
                );
                self.saved = self.values.clone();
                self.reload = true;
            }
            Err(e) => {
                tracing::warn!("Could not save shader settings: {e}");
                self.error = Some(format!("Could not save: {e}"));
            }
        }
    }
}

impl MainMenu {
    /// The Shader Settings button: opens the selected pack's settings.
    pub(super) fn open_shader_settings(&mut self, key_bindings: &KeyBindings) {
        let Some(name) = self.shader_pack.clone() else {
            return;
        };
        let pack = self.shader_packs_dir.join(&name);
        let load_from = pack.clone();
        self.shader_settings = ShaderSettingsUi {
            load: Some(BgLoad::spawn(move || {
                Settings::load(&load_from).map_err(|e| e.to_string())
            })),
            pack,
            pack_name: name.strip_suffix(".zip").unwrap_or(&name).to_owned(),
            stack: vec![String::new()],
            ..ShaderSettingsUi::default()
        };
        self.scroll_offset = 0.0;
        self.set_screen(Screen::ShaderSettings, key_bindings);
    }

    /// Whether saved settings want the renderer to rebuild its pack, once.
    pub fn take_shader_reload(&mut self) -> bool {
        std::mem::take(&mut self.shader_settings.reload)
    }

    /// Leaves for the Shaders tab, saving first.
    fn close_shader_settings(&mut self, key_bindings: &KeyBindings) {
        self.shader_settings.apply();
        self.shader_settings.active_slider = None;
        self.set_screen(Screen::OptionsVideo, key_bindings);
    }

    pub(super) fn build_shader_settings(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        if let Some(loaded) = self.shader_settings.load.as_ref().and_then(BgLoad::poll) {
            self.shader_settings.load = None;
            match loaded {
                Ok((settings, values)) => {
                    self.shader_settings.saved = values.clone();
                    self.shader_settings.values = values;
                    self.shader_settings.settings = Some(settings);
                }
                Err(e) => self.shader_settings.error = Some(e),
            }
        }
        // Eternal: a changed option applies at once, behind the menu; a
        // slider once it's let go, so a drag rebuilds the pack once.
        if self.shader_settings.active_slider.is_none() {
            self.shader_settings.apply();
        }
        // Escape steps back a page, and off the first one is Done.
        if input.escape {
            if self.shader_settings.stack.len() > 1 {
                self.shader_settings.stack.pop();
                self.scroll_offset = 0.0;
            } else {
                self.close_shader_settings(key_bindings);
            }
            return super::helpers::empty_result();
        }

        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let cursor = input.cursor;
        let mut elements = vec![MenuElement::BlurBackground];
        common::push_menu_background(&mut elements, sw, sh);
        let mut hovered_any = false;
        let mut clicked_any = false;

        let page_name = self.shader_settings.page().to_owned();
        let title = match &self.shader_settings.settings {
            Some(s) => s.page_title(&page_name),
            None => "Shader Settings".to_owned(),
        };
        elements.push(MenuElement::Text {
            x: sw / 2.0,
            y: 8.0 * gs,
            text: title,
            scale: fs,
            color: WHITE,
            centered: true,
        });
        elements.push(MenuElement::Text {
            x: sw / 2.0,
            y: 8.0 * gs + fs + 3.0 * gs,
            text: self.shader_settings.pack_name.clone(),
            scale: fs,
            color: GREY,
            centered: true,
        });

        let top = 32.0 * gs;
        let bottom = sh - 58.0 * gs;
        let btn_h = 20.0 * gs;
        let row_h = 24.0 * gs;
        let gap = 4.0 * gs;
        let label_scroll = common::LabelScroll {
            text_width_fn,
            time_secs: self.created.elapsed().as_secs_f64(),
        };
        let mut tooltip: Option<(String, f32, f32)> = None;

        let Some(settings) = self.shader_settings.settings.clone() else {
            let note = match &self.shader_settings.error {
                Some(e) => (format!("Could not read the pack: {e}"), RED),
                None => ("Reading the pack's options...".to_owned(), GREY),
            };
            elements.push(MenuElement::Text {
                x: sw / 2.0,
                y: top + 10.0 * gs,
                text: note.0,
                scale: fs,
                color: note.1,
                centered: true,
            });
            let done = common::push_button(
                &mut elements,
                cursor,
                sw / 2.0 - 100.0 * gs,
                sh - 28.0 * gs,
                200.0 * gs,
                btn_h,
                gs,
                fs,
                "Done",
                true,
            );
            hovered_any |= done;
            if done && input.clicked {
                self.close_shader_settings(key_bindings);
                clicked_any = true;
            }
            return MainMenuResult {
                elements,
                action: MenuAction::None,
                cursor_pointer: hovered_any,
                clicked_button: clicked_any,
            };
        };

        let page = settings.page(&page_name);
        let columns = page.columns.max(1);
        let total_w = (sw - 16.0 * gs).min((columns as f32 * 155.0).max(200.0) * gs);
        let cell_w = (total_w - gap * (columns as f32 - 1.0)) / columns as f32;
        let left = (sw - total_w) / 2.0;
        let rows = page.entries.len().div_ceil(columns);
        let content_h = rows as f32 * row_h;
        let view_h = bottom - top;
        let max_scroll = (content_h - view_h).max(0.0);
        self.glide_list(
            common::hit_test(cursor, [0.0, top, sw, view_h]),
            -input.scroll_delta * row_h,
            max_scroll,
        );
        let scroll = self.scroll_offset;
        let in_view = cursor.1 >= top && cursor.1 < bottom;
        let list_cursor = if in_view {
            cursor
        } else {
            (f32::NEG_INFINITY, f32::NEG_INFINITY)
        };

        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: top,
            w: sw,
            h: view_h,
        });
        let mut changes: Vec<(String, Option<OptionValue>)> = Vec::new();
        let mut open_page: Option<String> = None;
        let mut next_profile = false;
        if page.entries.is_empty() {
            elements.push(MenuElement::Text {
                x: sw / 2.0,
                y: top + 10.0 * gs,
                text: "This page has no options.".to_owned(),
                scale: fs,
                color: GREY,
                centered: true,
            });
        }
        for (i, entry) in page.entries.iter().enumerate() {
            let x = left + (i % columns) as f32 * (cell_w + gap);
            let y = top + (i / columns) as f32 * row_h - scroll;
            if y + btn_h < top || y > bottom {
                continue;
            }
            match entry {
                Entry::Empty => {}
                Entry::Page(name) => {
                    let label = format!("{}...", settings.page_title(name));
                    let hit = common::push_button(
                        &mut elements,
                        list_cursor,
                        x,
                        y,
                        cell_w,
                        btn_h,
                        gs,
                        fs,
                        &label,
                        true,
                    );
                    hovered_any |= hit;
                    if hit {
                        tooltip = settings.page_comment(name).map(|t| (t, y, btn_h));
                        if input.clicked && settings.has_page(name) {
                            open_page = Some(name.clone());
                        }
                    }
                }
                Entry::Profile => {
                    let current = settings.current_profile(&self.shader_settings.values);
                    let name = current
                        .map_or_else(|| "Custom".to_owned(), |p| settings.profile_label(&p.name));
                    let label = format!("Profile: {name}");
                    let hit = common::push_button(
                        &mut elements,
                        list_cursor,
                        x,
                        y,
                        cell_w,
                        btn_h,
                        gs,
                        fs,
                        &label,
                        true,
                    );
                    hovered_any |= hit;
                    if hit {
                        tooltip = settings.profile_comment().map(|t| (t, y, btn_h));
                        if input.clicked {
                            next_profile = true;
                        }
                    }
                }
                Entry::Option(name) => {
                    let Some(value) = settings.value(name, &self.shader_settings.values) else {
                        continue;
                    };
                    let default = settings.options[name].default.clone();
                    let label = format!(
                        "{}: {}",
                        settings.label(name),
                        settings.value_label(name, &value)
                    );
                    let hit;
                    if settings.is_slider(name) {
                        let active = self.shader_settings.active_slider.as_deref() == Some(name);
                        let result = common::push_slider(
                            &mut elements,
                            list_cursor,
                            input.clicked,
                            input.mouse_held,
                            x,
                            y,
                            cell_w,
                            btn_h,
                            gs,
                            fs,
                            &label,
                            settings.slider_fraction(name, &value),
                            true,
                            false,
                            false,
                            active,
                            &label_scroll,
                        );
                        #[cfg(feature = "test-harness")]
                        crate::harness::buttons::note(&label, [x, y, cell_w, btn_h]);
                        hit = result.hovered;
                        if result.dragging {
                            self.shader_settings.active_slider = Some(name.clone());
                        } else if active {
                            self.shader_settings.active_slider = None;
                        }
                        if let Some(frac) = result.new_value
                            && let Some(v) = settings.slider_value(name, frac)
                            && v != value
                        {
                            changes.push((name.clone(), Some(v)));
                        }
                    } else {
                        // A value that isn't the default reads in gold.
                        let color = if value == default { WHITE } else { GOLD };
                        hit = common::push_button_label(
                            &mut elements,
                            list_cursor,
                            x,
                            y,
                            cell_w,
                            btn_h,
                            gs,
                            fs,
                            common::WidgetLabel::Text(&label, color),
                            true,
                            Some(&label_scroll),
                        );
                        if hit && input.clicked {
                            changes.push((name.clone(), Some(settings.cycle(name, &value, 1))));
                        }
                    }
                    hovered_any |= hit;
                    if hit {
                        if input.right_clicked {
                            // Back to the pack's own value.
                            changes.push((name.clone(), None));
                        }
                        let mut text = settings.comment(name).unwrap_or_default();
                        if value != default {
                            if !text.is_empty() {
                                text.push('\n');
                            }
                            text.push_str(&format!(
                                "Default: {} (right click to reset)",
                                settings.value_label(name, &default)
                            ));
                        }
                        if !text.is_empty() {
                            tooltip = Some((text, y, btn_h));
                        }
                    }
                }
            }
        }
        elements.push(MenuElement::ScissorPop);
        super::helpers::push_scrollbar(
            &mut elements,
            left + total_w + 6.0 * gs,
            top,
            view_h,
            content_h,
            scroll,
            gs,
            32.0,
        );

        // Footer: Reset All and Apply, then Back (off the main page) and Done.
        let ui = &self.shader_settings;
        let dirty = ui.dirty();
        let sub = ui.stack.len() > 1;
        let half = (310.0 * gs - 10.0 * gs) / 2.0;
        let fx = sw / 2.0 - 155.0 * gs;
        let mut footer = |elements: &mut Vec<MenuElement>, x, y, w, label: &str, enabled| {
            let hit = common::push_button(elements, cursor, x, y, w, btn_h, gs, fs, label, enabled);
            hovered_any |= hit && enabled;
            hit && enabled && input.clicked
        };
        let y1 = sh - 52.0 * gs;
        let y2 = sh - 28.0 * gs;
        let reset_all = footer(
            &mut elements,
            fx,
            y1,
            half,
            "Reset All",
            !ui.values.is_empty(),
        );
        let apply = footer(
            &mut elements,
            fx + half + 10.0 * gs,
            y1,
            half,
            "Apply",
            dirty,
        );
        let (back, done) = if sub {
            (
                footer(&mut elements, fx, y2, half, "Back", true),
                footer(&mut elements, fx + half + 10.0 * gs, y2, half, "Done", true),
            )
        } else {
            (
                false,
                footer(&mut elements, fx, y2, 310.0 * gs, "Done", true),
            )
        };

        if let Some((text, y, h)) = tooltip {
            common::push_widget_tooltip(
                &mut elements,
                cursor,
                sw,
                sh,
                gs,
                &text.replace('\n', " "),
                (y, h),
            );
        }

        // What the frame's clicks did.
        let ui = &mut self.shader_settings;
        for (name, value) in changes {
            match value {
                Some(v) => {
                    ui.values.insert(name, v);
                }
                None => {
                    ui.values.remove(&name);
                }
            }
            clicked_any = true;
        }
        if next_profile {
            ui.values = settings.step_profile(&ui.values, 1);
            clicked_any = true;
        }
        if let Some(page) = open_page {
            ui.stack.push(page);
            self.scroll_offset = 0.0;
            clicked_any = true;
        }
        if reset_all {
            ui.values.clear();
            clicked_any = true;
        }
        if apply {
            ui.apply();
            clicked_any = true;
        }
        if back {
            ui.stack.pop();
            self.scroll_offset = 0.0;
            clicked_any = true;
        }
        if done {
            self.close_shader_settings(key_bindings);
            clicked_any = true;
        }
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: hovered_any,
            clicked_button: clicked_any,
        }
    }
}
