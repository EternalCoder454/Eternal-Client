//! Eternal: one search over every settings screen. A box on the Options
//! screen filters the options of Video Settings (every tab, Controls, Chat,
//! Accessibility, Plugins and Voice Chat among them), Mouse, Music & Sounds,
//! Skin Customization, Online and Font Settings, and lists the matches as
//! real controls with a small grey line naming their screen. A click or drag
//! goes through the handlers the option's own screen uses, so nothing here
//! knows what an option does. Clearing the box brings Options back.
//!
//! Video Settings' tabs already build their options as rows
//! ([`MainMenu::video_groups`]); the vanilla-style grids are read as they
//! are built ([`capture_grid`]), so a screen's options are named once.

use std::cell::RefCell;

use super::*;

/// Where the box sits on Options, in GUI pixels, and its width.
const BOX_W: f32 = 124.0;
const BOX_H: f32 = 20.0;
const BOX_Y: f32 = 5.0;
/// The result list's row, wider than Settings' to hold long names.
const LIST_W: f32 = 300.0;
const LABEL_H: f32 = 10.0;
const ENTRY_GAP: f32 = 3.0;

/// What the box shows when empty, and how scripts find it.
pub(super) const SEARCH_HINT: &str = "Search Settings...";
const SEARCH_BOX: &str = "Search Settings";

/// The search's state, beside its text.
pub(in crate::ui::menu) struct Ui {
    pub(in crate::ui::menu) field: TextFieldState,
    /// The query last drawn, to scroll back to the top when it changes.
    seen: String,
}

impl Ui {
    pub(in crate::ui::menu) fn new() -> Self {
        Self {
            field: TextFieldState::new(MAX_SEARCH),
            seen: String::new(),
        }
    }
}

/// What a grid screen's builder handed over instead of drawing.
struct Grid {
    title: String,
    /// Each button's label, and the tooltip it carries.
    buttons: Vec<(String, String)>,
    sliders: Vec<(&'static str, f32)>,
}

thread_local! {
    static CAPTURE: RefCell<Option<Vec<Grid>>> = const { RefCell::new(None) };
}

/// Whether the search is reading the screens' options now.
pub(in crate::ui::menu) fn capturing() -> bool {
    CAPTURE.with(|capture| capture.borrow().is_some())
}

/// Called first by `build_options_grid`: while the search is reading the
/// grid screens, keeps this one's options and says to draw nothing. Options
/// that are disabled there (inert in this client) are left out.
pub(in crate::ui::menu) fn capture_grid(
    title: &str,
    rows: &[OptRow],
    sliders: &[(&'static str, f32)],
    disabled: &[&str],
    tooltips: &[(&str, &str)],
) -> bool {
    CAPTURE.with(|capture| {
        let mut capture = capture.borrow_mut();
        let Some(grids) = capture.as_mut() else {
            return false;
        };
        let mut labels: Vec<&str> = Vec::new();
        for row in rows {
            match row {
                OptRow::Header(_) => {}
                OptRow::Big(a) | OptRow::PairLeft(a) | OptRow::Center(a) => labels.push(a),
                OptRow::Pair(a, b) => labels.extend([*a, *b]),
            }
        }
        let buttons = labels
            .into_iter()
            .filter(|label| option_enabled(label, disabled))
            .map(|label| {
                let tip = tooltips
                    .iter()
                    .find(|(prefix, _)| label.starts_with(prefix))
                    .map_or("", |(_, tip)| tip);
                (label.to_owned(), tip.to_owned())
            })
            .collect();
        grids.push(Grid {
            title: title.to_owned(),
            buttons,
            sliders: sliders.to_vec(),
        });
        true
    })
}

/// The control a result shows.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Button,
    Slider { prefix: &'static str, value: f32 },
}

/// Which handlers a result's clicks go to.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Route {
    /// `apply_option_click` and `apply_slider`.
    Options,
    /// Settings' Plugins tab has handlers of its own, as does Voice Chat.
    Plugins,
    Voice,
    /// A button that opens a screen.
    Open(Dest),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Dest {
    Language,
    ResourcePacks,
}

/// One searchable option.
#[derive(Clone, Debug)]
struct Entry {
    /// The screen it lives on, as "Video › Performance".
    screen: String,
    /// The whole `Name: Value` label the option's handler knows it by.
    label: String,
    kind: Kind,
    enabled: bool,
    /// Its description or tooltip.
    description: String,
    route: Route,
}

impl Entry {
    /// Whether every word of `query` is in the option's name, its screen or
    /// its description, in any case.
    fn matches(&self, query: &str) -> bool {
        let haystack =
            format!("{} {} {}", self.label, self.screen, self.description).to_lowercase();
        query
            .split_whitespace()
            .all(|word| haystack.contains(&word.to_lowercase()))
    }

    /// The option's name, which tells two screens' copies of it apart.
    fn name(&self) -> String {
        split_label(&self.label).0.to_lowercase()
    }
}

/// `entries` the `query` leaves; all of them for an empty query.
fn filter<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    entries.iter().filter(|e| e.matches(query)).collect()
}

/// The screen a Settings tab is named by.
fn tab_screen(tab: VideoTab) -> String {
    match tab {
        VideoTab::General
        | VideoTab::Quality
        | VideoTab::Performance
        | VideoTab::Shaders
        | VideoTab::Profiles
        | VideoTab::Updates => format!("Video › {}", tab.name()),
        other => other.name().to_owned(),
    }
}

/// The screen a vanilla-style grid is named by.
fn grid_screen(title: &str) -> String {
    match title {
        "Mouse Settings" => "Controls › Mouse",
        "Music & Sounds" => "Sounds",
        "Online Options..." => "Online",
        "Font Settings" => "Language › Font",
        other => other,
    }
    .to_owned()
}

/// A grid's options as results. Its sliders are the buttons whose label
/// starts with their prefix.
fn grid_entries(grid: &Grid) -> Vec<Entry> {
    let screen = grid_screen(&grid.title);
    grid.buttons
        .iter()
        // The buttons that open screens are those screens' own entries.
        .filter(|(label, _)| !label.ends_with("..."))
        .map(|(label, tip)| {
            let kind = grid
                .sliders
                .iter()
                .find(|(prefix, _)| label.starts_with(prefix))
                .map_or(Kind::Button, |&(prefix, value)| Kind::Slider {
                    prefix,
                    value,
                });
            Entry {
                screen: screen.clone(),
                label: label.clone(),
                kind,
                enabled: true,
                description: tip.clone(),
                route: Route::Options,
            }
        })
        .collect()
}

/// `entries` with a second copy of an option (Controls' tab and Mouse
/// Settings both have Sensitivity) dropped.
fn dedupe(entries: Vec<Entry>) -> Vec<Entry> {
    let mut seen = std::collections::HashSet::new();
    entries
        .into_iter()
        .filter(|e| matches!(e.route, Route::Open(_)) || seen.insert(e.name()))
        .collect()
}

impl MainMenu {
    /// Every option of every settings screen, in screen order.
    fn search_entries(
        &mut self,
        sw: f32,
        sh: f32,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> Vec<Entry> {
        // The grid screens build their rows and hand them to the capture
        // instead of drawing.
        CAPTURE.with(|capture| *capture.borrow_mut() = Some(Vec::new()));
        let idle = MenuInput::default();
        let (w, h, tw, kb) = (sw, sh, text_width_fn, key_bindings);
        self.build_options(w, h, &idle, tw, kb);
        self.build_options_mouse(w, h, &idle, tw, kb);
        self.build_options_music(w, h, &idle, tw, kb);
        self.build_options_skin(w, h, &idle, tw, kb);
        self.build_options_online(w, h, &idle, tw, kb);
        self.build_options_font(w, h, &idle, tw, kb);
        let grids = CAPTURE
            .with(|capture| capture.borrow_mut().take())
            .unwrap_or_default();
        // Options' own (FOV) come first.
        let mut entries: Vec<Entry> = grids
            .iter()
            .filter(|g| g.title == "Options")
            .flat_map(grid_entries)
            .collect();
        for &tab in VideoTab::all() {
            let route = match tab {
                VideoTab::Plugins => Route::Plugins,
                VideoTab::Voice => Route::Voice,
                _ => Route::Options,
            };
            let screen = tab_screen(tab);
            for opt in self.video_groups(tab, sw, sh).into_iter().flatten() {
                let kind = match opt.control {
                    Control::Header => continue,
                    Control::Button => Kind::Button,
                    Control::Slider { prefix, value } => Kind::Slider { prefix, value },
                };
                entries.push(Entry {
                    screen: screen.clone(),
                    label: opt.label,
                    kind,
                    enabled: opt.enabled,
                    description: opt.description,
                    route,
                });
            }
        }

        // The other grid screens' options follow the tabs'.
        for grid in grids.iter().filter(|g| g.title != "Options") {
            entries.extend(grid_entries(grid));
        }

        // Language and Resource Packs are lists, not options; the search
        // opens them.
        for (label, dest, description) in [
            (
                "Language...",
                Dest::Language,
                "Pick the game's language, and its font settings.",
            ),
            (
                "Resource Packs...",
                Dest::ResourcePacks,
                "Choose and order resource packs and shader packs.",
            ),
        ] {
            entries.push(Entry {
                screen: "Options".to_owned(),
                label: label.to_owned(),
                kind: Kind::Button,
                enabled: true,
                description: description.to_owned(),
                route: Route::Open(dest),
            });
        }
        dedupe(entries)
    }

    /// The box on Options, which leaves the title and the rest of the
    /// screen as they are. Returns whether a query is typed.
    pub(in crate::ui::menu) fn push_settings_search_box(
        &mut self,
        elements: &mut Vec<MenuElement>,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
    ) -> bool {
        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let x = common::gui_aligned(sw, 308.0, gs, 0.5);
        let (y, w, h) = (BOX_Y * gs, BOX_W * gs, BOX_H * gs);
        #[cfg(feature = "test-harness")]
        crate::harness::buttons::note(SEARCH_BOX, [x, y, w, h]);
        self.text_field(
            elements,
            TextTarget::SettingsSearch,
            0,
            input,
            x,
            y,
            w,
            h,
            fs,
            gs,
            text_width_fn,
        );
        push_field_hint(
            elements,
            &self.settings_search.field,
            self.focused_field == Some(0),
            x,
            y,
            h,
            fs,
            gs,
            SEARCH_HINT,
        );
        // A cross at the end empties it.
        if !self.settings_search.field.value().is_empty() {
            let area = [x + w - h, y, h, h];
            #[cfg(feature = "test-harness")]
            crate::harness::buttons::note("Clear Search", area);
            let hovered = common::hit_test(input.cursor, area);
            elements.push(MenuElement::Text {
                x: area[0] + (h - text_width_fn("x", fs)) / 2.0,
                y: y + (h - fs) / 2.0,
                text: "x".into(),
                scale: fs,
                color: if hovered { WHITE } else { DIM },
                centered: false,
            });
            if hovered && input.clicked {
                self.settings_search.field.clear();
                self.settings_search.field.set_focused(false);
                self.focused_field = None;
            }
        }
        !self.settings_search.field.value().trim().is_empty()
    }

    /// Options while a query is typed: the matches as a list of live
    /// controls.
    pub(in crate::ui::menu) fn build_settings_search(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let px = |v: f32| v * gs;
        let cursor = input.cursor;
        let text_w = |text: &str| text_width_fn(text, fs);
        let mut elements = vec![MenuElement::BlurBackground];
        common::push_menu_background(&mut elements, sw, sh);
        let mut any_hovered = false;
        let mut any_clicked = false;

        let text = |elements: &mut Vec<MenuElement>, x: f32, y: f32, s: &str, scale: f32, color| {
            elements.push(MenuElement::Text {
                x,
                y,
                text: s.into(),
                scale,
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

        // The title, and the box where Options has it.
        elements.push(MenuElement::Text {
            x: common::gui_half_width(sw, gs),
            y: px(12.0),
            text: "Options".into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        self.push_settings_search_box(&mut elements, sw, sh, input, text_width_fn);
        let query = self.settings_search.field.value().trim().to_owned();
        if query != self.settings_search.seen {
            self.scroll_offset = 0.0;
            self.glide.clear();
            self.active_slider = None;
            self.settings_search.seen = query.clone();
        }

        let entries = self.search_entries(sw, sh, text_width_fn, key_bindings);
        let found = filter(&entries, &query);

        let top = px(BOX_Y + BOX_H + 8.0);
        let bottom = sh - px(34.0);
        let entry_h = px(LABEL_H + ROW_H + ENTRY_GAP);
        let content_h = entry_h * found.len() as f32;
        let max_scroll = (content_h - (bottom - top)).max(0.0);
        let col_x = (sw - px(LIST_W)) / 2.0;
        let row_w = px(LIST_W);
        self.glide_list(
            common::hit_test(cursor, [0.0, top, sw, bottom - top]),
            -input.scroll_delta * px(ROW_H),
            max_scroll,
        );
        let scrollbar_x = col_x + row_w + px(8.0);
        any_hovered |= self.drag_scrollbar(
            input,
            scrollbar_x,
            top,
            bottom - top,
            content_h,
            gs,
            px(32.0),
        );
        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: top,
            w: sw,
            h: bottom - top,
        });

        if found.is_empty() {
            elements.push(MenuElement::Text {
                x: sw / 2.0,
                y: top + px(20.0),
                text: format!("No settings match \"{query}\""),
                scale: fs,
                color: DIM,
                centered: true,
            });
        }

        let mut clicked: Option<&Entry> = None;
        let mut slid: Option<(&Entry, &'static str, f32)> = None;
        let mut hovered_tip: Option<(&Entry, f32)> = None;
        let in_view = |cursor: (f32, f32)| cursor.1 >= top && cursor.1 < bottom;
        let mut y = top - self.scroll_offset;
        for entry in &found {
            let row_y = y + px(LABEL_H);
            y += entry_h;
            // Off the list, nothing to draw or click.
            if row_y + px(ROW_H) < top || row_y - px(LABEL_H) > bottom {
                continue;
            }
            text(
                &mut elements,
                col_x + px(2.0),
                row_y - px(LABEL_H) + px(1.0),
                &entry.screen,
                fs * 0.8,
                DIM,
            );
            let area = [col_x, row_y, row_w, px(ROW_H)];
            #[cfg(feature = "test-harness")]
            crate::harness::buttons::note(&entry.label, area);
            let hit = in_view(cursor) && common::hit_test(cursor, area);
            let active = matches!(entry.kind, Kind::Slider { prefix, .. }
                if self.active_slider == Some(prefix));
            let hovered = entry.enabled && (hit || active);
            if hit || active {
                hovered_tip = Some((entry, row_y));
            }
            any_hovered |= hovered;
            rect(&mut elements, area, if hovered { ROW_HOVERED } else { ROW });
            let (name, value) = split_label(&entry.label);
            let color = if entry.enabled { WHITE } else { DIM };
            text(
                &mut elements,
                col_x + px(6.0),
                text_y(row_y, px(ROW_H)),
                name,
                fs,
                color,
            );
            let value_right = col_x + row_w - px(6.0);
            let track_w = (value_right
                - (col_x + px(6.0) + text_w(name) + px(8.0))
                - (text_w(&value).max(text_w("Unlimited")) + px(6.0)))
            .clamp(px(MIN_TRACK_W), px(TRACK_W));
            #[cfg(feature = "test-harness")]
            if let Kind::Slider { prefix, .. } = entry.kind {
                let track_x = value_right - track_w;
                for (end, x) in [("min", track_x), ("max", track_x + track_w)] {
                    let area = [x - px(1.0), row_y, px(2.0), px(ROW_H)];
                    crate::harness::buttons::note(&format!("{prefix} {end}"), area);
                }
            }
            match entry.kind {
                Kind::Slider {
                    prefix,
                    value: frac,
                } if hovered => {
                    let track_x = value_right - track_w;
                    let mid = row_y + px(ROW_H) / 2.0;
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
                    text(
                        &mut elements,
                        vx,
                        text_y(row_y, px(ROW_H)),
                        &value,
                        fs,
                        color,
                    );
                    let on_track = common::hit_test(
                        cursor,
                        [track_x - px(4.0), row_y, track_w + px(8.0), px(ROW_H)],
                    );
                    if input.clicked && hit && on_track {
                        self.active_slider = Some(prefix);
                    }
                    if self.active_slider == Some(prefix) {
                        if input.mouse_held || input.clicked {
                            let v = ((cursor.0 - track_x) / track_w).clamp(0.0, 1.0);
                            slid = Some((entry, prefix, v));
                        } else {
                            self.active_slider = None;
                            any_clicked = true;
                        }
                    }
                    let steps = input.arrow_steps();
                    if hit && steps != 0 {
                        let step = self.slider_key_step(prefix, track_w, gs);
                        slid = Some((entry, prefix, (frac + steps as f32 * step).clamp(0.0, 1.0)));
                    }
                }
                _ => {
                    text(
                        &mut elements,
                        value_right - text_w(&value),
                        text_y(row_y, px(ROW_H)),
                        &value,
                        fs,
                        color,
                    );
                    if hovered && input.clicked && entry.kind == Kind::Button {
                        clicked = Some(entry);
                    }
                }
            }
        }
        elements.push(MenuElement::ScissorPop);
        push_scrollbar(
            &mut elements,
            scrollbar_x,
            top,
            bottom - top,
            content_h,
            self.scroll_offset,
            gs,
            px(32.0),
        );

        if let Some((entry, row_y)) = hovered_tip
            && !entry.description.is_empty()
            && !self.scrollbar_drag.is_some()
        {
            common::push_widget_tooltip(
                &mut elements,
                cursor,
                sw,
                sh,
                gs,
                &entry.description,
                (row_y, px(ROW_H)),
            );
        }

        // Done, the screen's own footer button.
        let done_w = px(200.0);
        let done = [(sw - done_w) / 2.0, sh - px(27.0), done_w, px(20.0)];
        #[cfg(feature = "test-harness")]
        crate::harness::buttons::note("Done", done);
        let done_hovered = common::hit_test(cursor, done);
        any_hovered |= done_hovered;
        let label_scroll = common::LabelScroll {
            text_width_fn,
            time_secs: self.created.elapsed().as_secs_f64(),
        };
        common::push_button_scrolling(
            &mut elements,
            cursor,
            done[0],
            done[1],
            done[2],
            done[3],
            gs,
            fs,
            "Done",
            true,
            &label_scroll,
        );

        // Clicks and drags reach the option's own handlers.
        let slid = slid.map(|(entry, prefix, v)| (entry.route, prefix, v));
        let clicked = clicked.map(|entry| (entry.route, entry.label.clone()));
        if let Some((route, prefix, v)) = slid {
            match route {
                Route::Plugins => self.apply_plugin_slider(prefix, v),
                Route::Voice => self.apply_voice_slider(prefix, v),
                _ => self.apply_slider(prefix, v),
            }
        }
        if let Some((route, label)) = clicked {
            any_clicked = true;
            match route {
                Route::Plugins => self.apply_plugin_click(&label, key_bindings),
                Route::Voice => self.apply_voice_click(&label),
                Route::Open(dest) => self.open_from_search(dest, key_bindings),
                Route::Options if label == settings_tabs::KEY_BINDS => {
                    self.set_screen(Screen::OptionsKeybinds, key_bindings);
                }
                Route::Options => self.apply_option_click(&label, sw, sh, key_bindings),
            }
        }
        if done_hovered && input.clicked {
            any_clicked = true;
            self.set_screen(Screen::Main, key_bindings);
        }

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: any_clicked,
        }
    }

    /// A result that opens a screen, as its button on Options does.
    fn open_from_search(&mut self, dest: Dest, key_bindings: &KeyBindings) {
        match dest {
            Dest::Language => self.set_screen(Screen::OptionsLanguage, key_bindings),
            Dest::ResourcePacks => {
                self.rescan_packs = true;
                self.set_screen(Screen::OptionsResourcePacks, key_bindings);
                self.focused_field = Some(0);
                self.pack_search.set_focused(true);
            }
        }
    }

    /// Esc with a query typed clears it, as Esc in a search box does, instead
    /// of leaving Options. True when it did.
    pub(in crate::ui::menu) fn clear_settings_search_on_escape(
        &mut self,
        input: &MenuInput,
    ) -> bool {
        if input.escape && !self.settings_search.field.value().is_empty() {
            self.settings_search.field.clear();
            self.settings_search.field.set_focused(false);
            self.focused_field = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(screen: &str, label: &str, description: &str) -> Entry {
        Entry {
            screen: screen.to_owned(),
            label: label.to_owned(),
            kind: Kind::Button,
            enabled: true,
            description: description.to_owned(),
            route: Route::Options,
        }
    }

    #[test]
    fn the_filter_is_a_case_insensitive_substring_over_name_screen_and_description() {
        let entries = vec![
            entry("Video › General", "FOV: Normal", "How wide the view is."),
            entry(
                "Video › Performance",
                "Entity Culling: ON",
                "Skips hidden mobs.",
            ),
            entry("Chat", "Chat Opacity: 100%", ""),
        ];
        let names = |q: &str| -> Vec<&str> {
            filter(&entries, q)
                .iter()
                .map(|e| e.label.as_str())
                .collect()
        };
        assert_eq!(names("fov"), ["FOV: Normal"]);
        assert_eq!(names("FOV"), ["FOV: Normal"]);
        assert_eq!(names("performance"), ["Entity Culling: ON"]);
        assert_eq!(names("hidden"), ["Entity Culling: ON"]);
        assert_eq!(names("chat"), ["Chat Opacity: 100%"]);
        assert_eq!(names("video").len(), 2);
        assert_eq!(names("entity cull"), ["Entity Culling: ON"]);
        assert!(names("zzz").is_empty());
        assert_eq!(names("").len(), 3);
    }

    #[test]
    fn a_grid_hands_over_its_enabled_buttons_with_their_tooltips_and_sliders() {
        let rows = [
            OptRow::Pair("Cape: ON", "Volume: 50%"),
            OptRow::PairLeft("Inert: OFF"),
        ];
        let tips = [("Cape:", "Shows your cape.")];
        assert!(!capture_grid("Skin", &rows, &[], &[], &tips), "idle");
        CAPTURE.with(|c| *c.borrow_mut() = Some(Vec::new()));
        assert!(capture_grid(
            "Skin",
            &rows,
            &[("Volume:", 0.5)],
            &["Inert:"],
            &tips
        ));
        let grids = CAPTURE.with(|c| c.borrow_mut().take()).unwrap();
        let entries = grid_entries(&grids[0]);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].label, "Cape: ON");
        assert_eq!(entries[0].description, "Shows your cape.");
        assert_eq!(entries[0].kind, Kind::Button);
        assert_eq!(
            entries[1].kind,
            Kind::Slider {
                prefix: "Volume:",
                value: 0.5
            }
        );
    }

    #[test]
    fn a_second_copy_of_an_option_is_dropped() {
        let entries = dedupe(vec![
            entry("Controls", "Sensitivity: 100%", ""),
            entry("Controls › Mouse", "Sensitivity: 100%", ""),
            entry("Chat", "Chat Opacity: 100%", ""),
        ]);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].screen, "Controls");
    }

    #[test]
    fn every_screen_contributes_options_and_none_is_drawn_while_reading() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-settings-search-test", &mut key_bindings);
        let text_width = |_: &str, _: f32| 0.0;
        let tw: common::TextWidthFn = &text_width;
        let entries = menu.search_entries(1920.0, 1080.0, tw, &key_bindings);
        for screen in [
            "Video › General",
            "Video › Performance",
            "Video › Shaders",
            "Controls",
            "Chat",
            "Accessibility",
            "Plugins",
            "Sounds",
            "Skin Customization",
            "Options",
        ] {
            assert!(
                entries.iter().any(|e| e.screen == screen),
                "no options from {screen}"
            );
        }
        let found = filter(&entries, "fov");
        assert!(found.iter().any(|e| e.label.starts_with("FOV")));
        // Reading the grids leaves the capture off.
        assert!(CAPTURE.with(|c| c.borrow().is_none()));
    }

    #[test]
    fn typing_lists_matches_and_a_click_changes_the_option() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-settings-search-click-test", &mut key_bindings);
        let text_width = |_: &str, _: f32| 0.0;
        let tw: common::TextWidthFn = &text_width;
        let (sw, sh) = (800.0, 600.0);
        menu.settings_search
            .field
            .set_value("cape:", 100.0, &|_| 0.0);
        let before = menu.skin_cape;
        // Find the Cape row as the harness would.
        let entries = menu.search_entries(sw, sh, tw, &key_bindings);
        assert!(
            filter(&entries, "cape:")
                .iter()
                .any(|e| e.label.starts_with("Cape:"))
        );
        // The first result sits under the box at gs 1: label line, then row.
        let y = BOX_Y + BOX_H + 8.0 + LABEL_H + ROW_H / 2.0;
        let input = MenuInput {
            cursor: (sw / 2.0, y),
            clicked: true,
            ..MenuInput::default()
        };
        menu.build_settings_search(sw, sh, &input, tw, &key_bindings);
        assert_ne!(menu.skin_cape, before, "the click flipped the option");
    }
}
