//! The singleplayer world list, ported from vanilla `SelectWorldScreen` and
//! `WorldSelectionList`.
//!
//! Its geometry differs from the server list's: a taller header to fit the
//! search box, narrower rows, and a six-button footer.

use eternal_text::text_span::TextSpan;

use super::*;
use crate::ui::world_list::{Difficulty, GameMode, WorldSummary};

const WORLD_ROW_W: f32 = 270.0;
const HEADER_H: f32 = 49.0;
const FOOTER_H: f32 = 60.0;
const WIDE_BTN_W: f32 = 150.0;
const NARROW_BTN_W: f32 = 71.0;
const ICON_SIZE: f32 = 32.0;
const SEARCH_W: f32 = 200.0;
/// Vanilla's footer grid spaces columns by 8 and rows by 4 (`BTN_GAP`).
const FOOTER_COL_GAP: f32 = 8.0;

/// Vanilla's `0x808080` for the folder and info lines.
const COL_GREY: [f32; 4] = [0.502, 0.502, 0.502, 1.0];
/// Vanilla's `0xFF0000` for a hardcore world.
const COL_HARDCORE: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
/// Vanilla `ChatFormatting.RED`, for a world that can't be opened.
const COL_INCOMPATIBLE: [f32; 4] = [1.0, 0.333, 0.333, 1.0];
/// Vanilla `WorldSelectionList.INCOMPATIBLE_VERSION_TOOLTIP`, split at 175.
const INCOMPATIBLE_TOOLTIP: &str =
    "This world cannot be opened because it was created by an incompatible version.";
const INCOMPATIBLE_TOOLTIP_WIDTH: f32 = 175.0;

impl MainMenu {
    pub fn open_world_list(
        &mut self,
        _gs: f32,
        _wf: &dyn Fn(&str) -> f32,
        key_bindings: &KeyBindings,
    ) {
        // Eternal: scanned off the main thread (`can_open` reads every region
        // header); the list shows empty and "Loading..." until it lands, and
        // vanilla's skip to the create screen for no worlds waits for it.
        self.world_list = crate::ui::world_list::WorldList::empty(&self.saves_dir);
        self.start_world_scan(true);
        self.set_screen(Screen::WorldList, key_bindings);
        self.scroll_offset = 0.0;
        self.selected_world = None;
        self.world_search.clear();
    }

    /// Eternal: rescans on a worker thread, replacing the list when it's done.
    pub fn rescan_worlds(&mut self) {
        self.start_world_scan(false);
    }

    fn start_world_scan(&mut self, opening: bool) {
        let dir = self.saves_dir.clone();
        self.world_scan = Some((
            super::bg_load::BgLoad::spawn(move || crate::ui::world_list::WorldList::scan(&dir)),
            opening,
        ));
    }

    /// Eternal: takes a finished scan. `true` when it was the opening one and
    /// found no worlds, which sends the player to the create screen.
    fn poll_world_scan(&mut self) -> bool {
        let Some((load, opening)) = &self.world_scan else {
            return false;
        };
        let opening = *opening;
        let Some(list) = load.poll() else {
            return false;
        };
        self.world_scan = None;
        self.world_list = list;
        // Eternal: their icons next, off the main thread too.
        let dir = self.saves_dir.clone();
        let folders: Vec<String> = self
            .world_list
            .worlds
            .iter()
            .map(|w| w.folder.clone())
            .collect();
        self.world_icon_load = Some(super::bg_load::BgLoad::spawn(move || {
            load_world_icons(&dir, &folders)
        }));
        if self
            .selected_world
            .as_deref()
            .is_some_and(|f| self.world_list.get(f).is_none())
        {
            self.selected_world = None;
        }
        opening && self.world_list.worlds.is_empty()
    }

    pub fn build_world_list(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let gap = BTN_GAP * gs;
        let header_h = HEADER_H * gs;
        let footer_h = FOOTER_H * gs;
        let entry_h = ENTRY_H * gs;
        let row_w = WORLD_ROW_W * gs;
        let cursor = input.cursor;
        let clicked = input.clicked;

        if self.poll_world_scan() {
            self.open_create_world(gs, &|t: &str| text_width_fn(t, fs), key_bindings);
            return empty_result();
        }
        if input.f5 {
            self.rescan_worlds();
        }
        if input.escape {
            self.world_scan = None;
            self.set_screen(Screen::Main, key_bindings);
            return empty_result();
        }

        let list_top = header_h;
        let list_bottom = screen_h - footer_h;
        let list_h = list_bottom - list_top;

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;
        let mut action = MenuAction::None;
        let mut incompatible_tooltip = false;
        let playable = crate::singleplayer::AVAILABLE;

        // Eternal: an outcome shows for a few seconds where the title is.
        self.poll_world_backup();
        let (title, title_color) = self
            .world_notice()
            .unwrap_or_else(|| ("Select World".into(), WHITE));
        elements.push(MenuElement::Text {
            x: common::gui_half_width(screen_w, gs),
            y: 8.0 * gs,
            text: title,
            scale: fs,
            color: title_color,
            centered: true,
        });

        let search_w = SEARCH_W * gs;
        let search_x = common::gui_centered(screen_w, SEARCH_W, gs);
        let search_y = 21.0 * gs;
        let field_h = FIELD_H * gs;
        self.text_field(
            &mut elements,
            TextTarget::WorldSearch,
            0,
            input,
            search_x,
            search_y,
            search_w,
            field_h,
            fs,
            gs,
            text_width_fn,
        );
        push_field_hint(
            &mut elements,
            &self.world_search,
            self.focused_field == Some(0),
            search_x,
            search_y,
            field_h,
            fs,
            gs,
            "Search...",
        );

        push_menu_backdrop(&mut elements, 0.0, list_top, screen_w, list_h, gs);
        push_separator(
            &mut elements,
            0.0,
            list_top - SEP_H * gs,
            screen_w,
            SEP_H * gs,
        );
        push_separator(&mut elements, 0.0, list_bottom, screen_w, SEP_H * gs);

        let filter = self.world_search.value().to_lowercase();
        let visible: Vec<usize> = self
            .world_list
            .worlds
            .iter()
            .enumerate()
            .filter(|(_, w)| {
                w.name.to_lowercase().contains(&filter) || w.folder.to_lowercase().contains(&filter)
            })
            .map(|(i, _)| i)
            .collect();

        let list_pad = 4.0 * gs;
        let total_content = list_pad * 2.0 + visible.len() as f32 * entry_h;
        self.scroll_region(input, [0.0, list_top, screen_w, list_h], total_content, gs);

        let list_left = common::gui_row_left(screen_w, WORLD_ROW_W, gs);

        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: list_top,
            w: screen_w,
            h: list_h,
        });

        if self.world_scan.is_some() && self.world_list.worlds.is_empty() {
            elements.push(MenuElement::Text {
                x: common::gui_half_width(screen_w, gs),
                y: list_top + 20.0 * gs,
                // Vanilla `selectWorld.loading_list`.
                text: "Loading World List".into(),
                scale: fs,
                color: COL_GREY,
                centered: true,
            });
        }

        for (slot, &idx) in visible.iter().enumerate() {
            let world = &self.world_list.worlds[idx];
            let ey = list_top + list_pad + slot as f32 * entry_h - self.scroll_offset;
            if ey + entry_h < list_top || ey > list_bottom {
                continue;
            }

            let rect = [list_left, ey, row_w, entry_h];
            let selected = self.selected_world.as_deref() == Some(world.folder.as_str());
            // The rows draw inside a scissor that does not clip hit-testing.
            let hovered =
                common::hit_test(cursor, rect) && cursor.1 >= list_top && cursor.1 <= list_bottom;
            any_hovered |= hovered;

            if selected || hovered {
                elements.push(MenuElement::Rect {
                    x: rect[0],
                    y: rect[1],
                    w: rect[2],
                    h: rect[3],
                    corner_radius: 0.0,
                    color: if selected {
                        [1.0, 1.0, 1.0, 0.12]
                    } else {
                        [1.0, 1.0, 1.0, 0.04]
                    },
                });
            }
            if selected {
                push_outline(&mut elements, rect[0], rect[1], rect[2], rect[3], gs);
            }

            let icon_size = ICON_SIZE * gs;
            let icon_x = rect[0] + SERVER_ENTRY_PAD * gs;
            let icon_y = rect[1] + SERVER_ENTRY_PAD * gs;
            let text_x = icon_x + 35.0 * gs;

            let icon = [icon_x, icon_y, icon_size, icon_size];
            // Eternal: the world's own icon once it has one (taken on its
            // first join, as vanilla does).
            if self.world_has_icon(&world.folder) {
                elements.push(MenuElement::Favicon {
                    x: icon_x,
                    y: icon_y,
                    size: icon_size,
                    address: format!("world/{}", world.folder),
                });
            } else {
                push_icon(&mut elements, icon, SpriteId::UnknownServer);
            }

            let on_icon = hovered && common::hit_test(cursor, icon);

            if hovered {
                // Vanilla dims the icon only, not the whole row.
                elements.push(MenuElement::Rect {
                    x: icon[0],
                    y: icon[1],
                    w: icon[2],
                    h: icon[3],
                    corner_radius: 0.0,
                    color: eternal_text::text::argb32(ICON_HOVER_FILL),
                });
                let sprite = match (world.incompatible, on_icon) {
                    (true, true) => SpriteId::WorldErrorHighlighted,
                    (true, false) => SpriteId::WorldError,
                    (false, true) => SpriteId::WorldJoinHighlighted,
                    (false, false) => SpriteId::WorldJoin,
                };
                push_icon(&mut elements, icon, sprite);
                incompatible_tooltip |= world.incompatible && on_icon;
            }

            // Vanilla `WorldSelectionList.WorldListEntry`: the name and folder
            // lines stop at the row's edge with an ellipsis.
            let text_w = rect[0] + rect[2] - text_x - SERVER_ENTRY_PAD * gs;
            let fit =
                |t: &str| super::friends_layout::ellipsize(t, text_w, &|s| text_width_fn(s, fs));
            elements.push(MenuElement::Text {
                x: text_x,
                y: icon_y + 1.0 * gs,
                text: fit(&world.name),
                scale: fs,
                color: WHITE,
                centered: false,
            });
            elements.push(MenuElement::Text {
                x: text_x,
                y: icon_y + 12.0 * gs,
                text: fit(&match world.last_played {
                    0 => world.folder.clone(),
                    millis => format!("{} ({})", world.folder, format_last_played(millis)),
                }),
                scale: fs,
                color: COL_GREY,
                centered: false,
            });
            elements.push(MenuElement::TextSpans {
                x: text_x,
                y: icon_y + 21.0 * gs,
                spans: info_line(world),
                scale: fs,
                centered: false,
            });

            if clicked && hovered {
                let folder = world.folder.clone();
                // Vanilla `MouseHandler` keys the double click on time alone,
                // so the second click may land on a different row.
                let double = self.last_click_time.elapsed().as_millis() < DOUBLE_CLICK_MS;

                if playable && !world.incompatible && (on_icon || double) {
                    action = MenuAction::PlayWorld { folder };
                } else {
                    self.selected_world = Some(folder);
                    self.last_click_time = Instant::now();
                }
            }
        }

        elements.push(MenuElement::ScissorPop);
        if incompatible_tooltip {
            common::push_wrapped_tooltip(
                &mut elements,
                cursor,
                screen_w,
                screen_h,
                gs,
                INCOMPATIBLE_TOOLTIP.into(),
                COL_INCOMPATIBLE,
                INCOMPATIBLE_TOOLTIP_WIDTH,
                text_width_fn,
            );
        }
        push_list_scrollbar(
            &mut elements,
            screen_w,
            list_top,
            list_h,
            total_content,
            self.scroll_offset,
            gs,
        );

        let wide_w = WIDE_BTN_W * gs;
        let narrow_w = NARROW_BTN_W * gs;
        let col_gap = FOOTER_COL_GAP * gs;
        let grid_w = narrow_w * 4.0 + col_gap * 3.0;
        let grid_x = common::gui_centered(screen_w, grid_w / gs, gs);
        let row1_y = list_bottom + (footer_h - (btn_h * 2.0 + gap)) / 2.0;
        let row2_y = row1_y + btn_h + gap;
        let col = |n: f32| grid_x + (narrow_w + col_gap) * n;

        self.focus_advance(input);
        let mut ctx = self.make_focus_ctx(input);

        let has_sel = self.selected_world.is_some();
        // Vanilla `LevelSummary::primaryActionActive` and `canEdit`.
        let can_open = self
            .selected_world
            .as_deref()
            .and_then(|folder| self.world_list.get(folder))
            .is_some_and(|world| !world.incompatible);
        let tipped = |elements: &mut Vec<MenuElement>,
                      ctx: &mut FocusCtx,
                      hov: &mut bool,
                      r: [f32; 4],
                      label: &str,
                      enabled: bool,
                      tip: Option<&str>| {
            let fired = push_button_f(
                elements, ctx, hov, cursor, clicked, r[0], r[1], r[2], r[3], gs, label, enabled,
            );
            if let Some(tip) = tip {
                push_hover_tooltip(elements, cursor, screen_w, screen_h, gs, r, tip);
            }
            fired
        };

        // Emission order is the tab ring, so keep vanilla's grid order.
        if tipped(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            [grid_x, row1_y, wide_w, btn_h],
            "Play Selected World",
            can_open && playable,
            (!playable).then_some(crate::singleplayer::UNAVAILABLE_MESSAGE),
        ) && let Some(folder) = self.selected_world.clone()
        {
            action = MenuAction::PlayWorld { folder };
        }
        // Vanilla `WorldListEntry.keyPressed`: Enter plays the selected
        // world when no button has the keyboard's focus.
        if input.enter
            && self.focus.is_none()
            && can_open
            && playable
            && matches!(action, MenuAction::None)
            && let Some(folder) = self.selected_world.clone()
        {
            action = MenuAction::PlayWorld { folder };
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            col(2.0),
            row1_y,
            wide_w,
            btn_h,
            gs,
            "Create New World",
            true,
        ) {
            self.open_create_world(gs, &|t: &str| text_width_fn(t, fs), key_bindings);
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            col(0.0),
            row2_y,
            narrow_w,
            btn_h,
            gs,
            "Edit",
            can_open,
        ) && let Some(folder) = self.selected_world.clone()
        {
            self.open_edit_world(folder, gs, &|t: &str| text_width_fn(t, fs), key_bindings);
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            col(1.0),
            row2_y,
            narrow_w,
            btn_h,
            gs,
            "Delete",
            has_sel,
        ) && let Some(folder) = self.selected_world.clone()
        {
            self.set_screen(Screen::ConfirmDeleteWorld(folder), key_bindings);
        }
        // Vanilla `WorldSelectionList.recreateWorld`: Create World with the
        // selected world's settings.
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            col(2.0),
            row2_y,
            narrow_w,
            btn_h,
            gs,
            "Re-Create",
            can_open,
        ) && let Some(folder) = self.selected_world.clone()
        {
            self.open_recreate_world(&folder, gs, &|t: &str| text_width_fn(t, fs), key_bindings);
            return empty_result();
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            col(3.0),
            row2_y,
            narrow_w,
            btn_h,
            gs,
            "Back",
            true,
        ) {
            self.set_screen(Screen::Main, key_bindings);
        }

        self.finish_focus(&ctx);

        MainMenuResult {
            elements,
            action,
            cursor_pointer: any_hovered,
            clicked_button: (clicked && any_hovered) || ctx.fired,
        }
    }
}

/// Vanilla keys tooltips off hover alone, ignoring the button's active flag.
fn push_hover_tooltip(
    elements: &mut Vec<MenuElement>,
    cursor: (f32, f32),
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    rect: [f32; 4],
    text: &str,
) {
    if common::hit_test(cursor, rect) {
        common::push_tooltip(elements, cursor, screen_w, screen_h, gs, text);
    }
}

fn push_icon(elements: &mut Vec<MenuElement>, rect: [f32; 4], sprite: SpriteId) {
    elements.push(MenuElement::Image {
        x: rect[0],
        y: rect[1],
        w: rect[2],
        h: rect[3],
        sprite,
        tint: WHITE,
    });
}

/// Vanilla `LevelSummary::createInfo`, minus the lock, conversion and backup
/// states pomme has no model for.
pub fn info_line(world: &WorldSummary) -> Vec<TextSpan> {
    if world.incompatible {
        return vec![TextSpan::new(
            format!("Incompatible version: {}", world.version),
            COL_INCOMPATIBLE,
        )];
    }
    let grey = |text: String| TextSpan::new(text, COL_GREY);

    let mut spans = Vec::new();
    if world.hardcore {
        spans.push(TextSpan::new("Hardcore Mode".into(), COL_HARDCORE));
    } else {
        spans.push(grey(world.game_mode.label().into()));
    }
    if world.allow_commands {
        spans.push(grey(", Commands".into()));
    }
    spans.push(grey(format!(", Version: {}", world.version)));
    spans
}

/// Vanilla shows the last-played time in the short local date format; pomme has
/// no localisation, so this is the en-US one it would pick.
pub fn format_last_played(millis: u64) -> String {
    const FORMAT: &[time::format_description::FormatItem<'_>] = time::macros::format_description!(
        "[month padding:none]/[day padding:none]/[year repr:last_two], \
         [hour repr:12 padding:none]:[minute] [period]"
    );

    let offset = eternal_world::local_time::offset_at((millis / 1000) as i64)
        .unwrap_or(time::UtcOffset::UTC);
    time::OffsetDateTime::from_unix_timestamp((millis / 1000) as i64)
        .ok()
        // Checked: a save's last-played time near the year 9999 passed it
        // in a time zone ahead of UTC, and `to_offset` panicked.
        .and_then(|t| t.checked_to_offset(offset))
        .and_then(|t| t.format(&FORMAT).ok())
        .unwrap_or_else(|| "unknown".into())
}

/// Which of vanilla's three create-world tabs is showing.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum CreateTab {
    #[default]
    Game,
    World,
    More,
    /// Eternal: which server runs the world, its version and add-ons.
    Server,
    /// Eternal: the server plugins page, opened from More.
    Plugins,
}

/// Vanilla offers three modes here but stores two: hardcore is Survival plus a
/// flag, and it forces difficulty to Hard and cheats off.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectedMode {
    #[default]
    Survival,
    Hardcore,
    Creative,
}

impl SelectedMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Survival => Self::Hardcore,
            Self::Hardcore => Self::Creative,
            Self::Creative => Self::Survival,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Survival => "Survival",
            Self::Hardcore => "Hardcore",
            Self::Creative => "Creative",
        }
    }

    /// Vanilla `selectWorld.gameMode.<name>.info`.
    pub fn info(self) -> &'static str {
        match self {
            Self::Survival => {
                "Explore a mysterious world where you build, collect, craft, and fight monsters."
            }
            Self::Hardcore => {
                "Survival Mode locked to 'Hard' difficulty. You can't respawn if you die."
            }
            Self::Creative => {
                "Create, build, and explore without limits. You can fly, have endless materials, \
                 and can't be hurt by monsters."
            }
        }
    }

    fn stored(self) -> (GameMode, bool) {
        match self {
            Self::Survival => (GameMode::Survival, false),
            Self::Hardcore => (GameMode::Survival, true),
            Self::Creative => (GameMode::Creative, false),
        }
    }
}

#[derive(Default)]
pub struct CreateWorldState {
    pub tab: CreateTab,
    pub mode: SelectedMode,
    pub difficulty: Difficulty,
    /// Eternal: World Type, Generate Structures and Bonus Chest.
    pub opts: crate::ui::world_list::WorldGenOptions,
    /// Eternal: the server plugins installed, and the ids ticked.
    pub installed: Vec<eternal_server_plugin_api::manifest::Installed>,
    pub plugins: Vec<String>,
    /// `None` until the player touches the control, which is when vanilla stops
    /// deriving it from the game mode.
    pub allow_commands: Option<bool>,
    pub folder: String,
    folder_for: String,
}

impl CreateWorldState {
    pub fn hardcore(&self) -> bool {
        self.mode == SelectedMode::Hardcore
    }

    pub fn difficulty(&self) -> Difficulty {
        if self.hardcore() {
            Difficulty::Hard
        } else {
            self.difficulty
        }
    }

    /// The field this tab shows, if any.
    pub fn field_target(&self) -> Option<TextTarget> {
        match self.tab {
            CreateTab::Game => Some(TextTarget::WorldName),
            CreateTab::World => Some(TextTarget::WorldSeed),
            CreateTab::Server => Some(TextTarget::JavaArgs),
            CreateTab::More | CreateTab::Plugins => None,
        }
    }

    pub fn allow_commands(&self) -> bool {
        if self.hardcore() {
            return false;
        }
        self.allow_commands
            .unwrap_or(self.mode == SelectedMode::Creative)
    }
}

const TAB_BAR_H: f32 = 24.0;
const TAB_BAR_MAX_W: f32 = 400.0;
const TAB_BAR_MARGIN: f32 = 28.0;
const NAME_FIELD_W: f32 = 208.0;
const SEED_FIELD_W: f32 = 308.0;
const OPTION_W: f32 = 210.0;
const HALF_OPTION_W: f32 = 150.0;
const SWITCH_W: f32 = 44.0;
const LABEL_GAP: f32 = 4.0;
const ROW_GAP: f32 = 8.0;
const COL_GAP: f32 = 10.0;
/// Vanilla `EditWorldScreen` spaces its column by 5 with 20-unit spacers.
const EDIT_SPACING: f32 = 5.0;
const EDIT_SPACER: f32 = 20.0;

impl MainMenu {
    pub fn open_create_world(
        &mut self,
        gs: f32,
        wf: &dyn Fn(&str) -> f32,
        key_bindings: &KeyBindings,
    ) {
        self.create = CreateWorldState::default();
        self.create.installed = self.scan_server_plugins();
        // Eternal: Fabric by default.
        self.world_server = super::world_server::WorldServerUi::for_new_world();
        self.java_args.set_value(
            eternal_localserver::world::DEFAULT_JAVA_ARGS,
            (OPTION_W * 1.5 - FIELD_TEXT_PAD) * gs,
            wf,
        );
        // Eternal: show the arguments from their start, not their tail.
        self.java_args
            .move_cursor_to_start(false, (OPTION_W * 1.5 - FIELD_TEXT_PAD) * gs, wf);
        self.world_name
            .set_value("New World", (NAME_FIELD_W - FIELD_TEXT_PAD) * gs, wf);
        self.world_seed.clear();
        self.set_screen(Screen::CreateWorld, key_bindings);
        self.focused_field = Some(0);
        self.world_name.set_focused(true);
    }

    /// Vanilla `CreateWorldScreen.createFromExisting`: the world's name,
    /// seed (its real one, a random seed included), modes, generator options
    /// and server, for a fresh copy in a new folder.
    fn open_recreate_world(
        &mut self,
        folder: &str,
        gs: f32,
        wf: &dyn Fn(&str) -> f32,
        key_bindings: &KeyBindings,
    ) {
        let Some(summary) = self.world_list.get(folder).cloned() else {
            return;
        };
        self.open_create_world(gs, wf, key_bindings);
        let dir = self.saves_dir.join(folder);
        self.create.mode = if summary.hardcore {
            SelectedMode::Hardcore
        } else {
            match summary.game_mode {
                GameMode::Survival => SelectedMode::Survival,
                GameMode::Creative => SelectedMode::Creative,
            }
        };
        self.create.difficulty = summary.difficulty;
        self.create.allow_commands = Some(summary.allow_commands);
        self.create.opts = summary.opts;
        self.world_name
            .set_value(&summary.name, (NAME_FIELD_W - FIELD_TEXT_PAD) * gs, wf);
        let seed = crate::ui::world_list::saved_seed(&dir)
            .map(|s| s.to_string())
            .unwrap_or_else(|| summary.seed.clone());
        self.world_seed
            .set_value(&seed, (SEED_FIELD_W - FIELD_TEXT_PAD) * gs, wf);
        // The same server and version; its add-ons are chosen again.
        let server = eternal_localserver::world::WorldServer::load(&dir);
        self.world_server.server.kind = server.kind;
        self.world_server.server.version = server.version;
        self.java_args.set_value(
            &server.java_args,
            (OPTION_W * 1.5 - FIELD_TEXT_PAD) * gs,
            wf,
        );
        // Eternal: show the arguments from their start, not their tail.
        self.java_args
            .move_cursor_to_start(false, (OPTION_W * 1.5 - FIELD_TEXT_PAD) * gs, wf);
    }

    pub fn build_create_world(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let field_h = FIELD_H * gs;
        let row_gap = ROW_GAP * gs;
        let cursor = input.cursor;
        let clicked = input.clicked;
        let cx = common::gui_half_width(screen_w, gs);

        if input.escape {
            self.leave_create_world(key_bindings);
            return empty_result();
        }

        // Eternal: Tab runs through the name field, then Create and Cancel.
        let fields = u8::from(self.create.field_target().is_some());
        self.form_tab(input, fields);
        let mut ctx = self.make_focus_ctx(input);

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;
        let inert = |elements: &mut Vec<MenuElement>,
                     any_hovered: &mut bool,
                     x: f32,
                     y: f32,
                     w: f32,
                     label: &str| {
            push_button(
                elements,
                any_hovered,
                cursor,
                x,
                y,
                w,
                btn_h,
                gs,
                label,
                false,
            );
            push_hover_tooltip(
                elements,
                cursor,
                screen_w,
                screen_h,
                gs,
                [x, y, w, btn_h],
                "Not available yet",
            );
        };

        // Tab bar across the top.
        let tab_h = TAB_BAR_H * gs;
        // Vanilla `MenuTabBar.arrangeElements`, rounding with
        // `Mth.roundToward(.., 2)`.
        let tabs = [
            (CreateTab::Game, "Game"),
            (CreateTab::World, "World"),
            (CreateTab::Server, "Server"),
            (CreateTab::More, "More"),
        ];
        let even = |v: f32| (v.floor() / 2.0).ceil() * 2.0 * gs;
        let gui_w = common::gui_size(screen_w, gs);
        let tabs_w = gui_w.min(TAB_BAR_MAX_W) - TAB_BAR_MARGIN;
        let tab_w = even(tabs_w / tabs.len() as f32);
        let bar_x = even((gui_w - tabs_w) / 2.0);
        let tabs_end = bar_x + tabs.len() as f32 * tab_w;
        for (i, (tab, label)) in tabs.into_iter().enumerate() {
            let x = bar_x + tab_w * i as f32;
            let active = self.create.tab == tab
                || (tab == CreateTab::More && self.create.tab == CreateTab::Plugins);
            let hovered = common::hit_test(cursor, [x, 0.0, tab_w, tab_h]);
            any_hovered |= hovered;
            // Eternal: for the harness's `cursor_to_button`.
            #[cfg(feature = "test-harness")]
            crate::ui::harness_buttons::note(label, [x, 0.0, tab_w, tab_h]);
            let sprite = match (active, hovered) {
                (true, true) => SpriteId::TabSelectedHighlighted,
                (true, false) => SpriteId::TabSelected,
                (false, true) => SpriteId::TabHighlighted,
                (false, false) => SpriteId::Tab,
            };
            nine_slice(&mut elements, x, 0.0, tab_w, tab_h, sprite, 2.0 * gs);
            // The selected tab opens onto the page; the others sit 3 lower.
            let label_top = if active {
                push_menu_backdrop(
                    &mut elements,
                    x + 2.0 * gs,
                    2.0 * gs,
                    tab_w - 4.0 * gs,
                    tab_h - 2.0 * gs,
                    gs,
                );
                0.0
            } else {
                3.0 * gs
            };
            elements.push(MenuElement::Text {
                x: x + tab_w / 2.0,
                y: label_top + (tab_h - label_top - fs) / 2.0,
                text: label.into(),
                scale: fs,
                color: WHITE,
                centered: true,
            });
            if active {
                // Vanilla underlines the selected tab's label.
                let uw = text_width_fn(label, fs).min(tab_w - LABEL_GAP * gs);
                elements.push(MenuElement::Rect {
                    x: x + (tab_w - uw) / 2.0,
                    y: tab_h - 2.0 * gs,
                    w: uw,
                    h: gs,
                    corner_radius: 0.0,
                    color: WHITE,
                });
            }
            if clicked && hovered && !active {
                self.create.tab = tab;
                self.focused_field = None;
            }
        }
        // The header separator runs either side of the tabs, not under them.
        for (x, w) in [(0.0, bar_x), (tabs_end, screen_w - tabs_end)] {
            elements.push(MenuElement::Image {
                x,
                y: tab_h - SEP_H * gs,
                w,
                h: SEP_H * gs,
                sprite: SpriteId::HeaderSeparator,
                tint: WHITE,
            });
        }

        // Vanilla places the tab body a sixth of the way down the free space.
        let footer_h = HEADER_FOOTER_H * gs;
        let field_block = fs + LABEL_GAP * gs + field_h;
        let stack_h = match self.create.tab {
            CreateTab::Game => field_block + (btn_h + row_gap) * 3.0,
            CreateTab::World => {
                btn_h + row_gap + field_block + row_gap + btn_h * 2.0 + LABEL_GAP * gs
            }
            CreateTab::More | CreateTab::Plugins => btn_h * 3.0 + row_gap * 2.0,
            CreateTab::Server => btn_h * 3.0 + field_h + fs * 3.0 + row_gap * 4.0,
        };
        let mut y = tab_h + (screen_h - footer_h - tab_h - stack_h) / 6.0;
        let opt_w = OPTION_W * gs;
        let opt_x = cx - opt_w / 2.0;
        let half = HALF_OPTION_W * gs;

        match self.create.tab {
            CreateTab::Game => {
                let rect = self.labelled_field(
                    &mut elements,
                    input,
                    "World Name",
                    TextTarget::WorldName,
                    cx,
                    &mut y,
                    NAME_FIELD_W * gs,
                    LABEL_GAP * gs,
                    gs,
                    text_width_fn,
                );
                self.refresh_target_folder();
                if common::hit_test(cursor, rect) {
                    let tip = format!("Save folder: {}", self.create.folder);
                    common::push_tooltip(&mut elements, cursor, screen_w, screen_h, gs, &tip);
                }
                y += row_gap;

                let hardcore = self.create.hardcore();
                let cheats = if self.create.allow_commands() {
                    "ON"
                } else {
                    "OFF"
                };
                let rows = [
                    (
                        format!("Game Mode: {}", self.create.mode.label()),
                        true,
                        self.create.mode.info(),
                    ),
                    (
                        format!("Difficulty: {}", self.create.difficulty().label()),
                        !hardcore,
                        self.create.difficulty().info(),
                    ),
                    (
                        // Vanilla `selectWorld.allowCommands.new`.
                        format!("Allow Commands: {cheats}"),
                        !hardcore,
                        "Commands like /gamemode, /experience",
                    ),
                ];
                for (i, (label, enabled, info)) in rows.into_iter().enumerate() {
                    if push_button(
                        &mut elements,
                        &mut any_hovered,
                        cursor,
                        opt_x,
                        y,
                        opt_w,
                        btn_h,
                        gs,
                        &label,
                        enabled,
                    ) && clicked
                    {
                        match i {
                            0 => self.create.mode = self.create.mode.cycle(),
                            1 => self.create.difficulty = self.create.difficulty.cycle(),
                            _ => self.create.allow_commands = Some(!self.create.allow_commands()),
                        }
                    }
                    push_hover_tooltip(
                        &mut elements,
                        cursor,
                        screen_w,
                        screen_h,
                        gs,
                        [opt_x, y, opt_w, btn_h],
                        info,
                    );
                    y += btn_h + row_gap;
                }
            }
            CreateTab::World => {
                let left = cx - (half * 2.0 + COL_GAP * gs) / 2.0;
                // Vanilla's order. Eternal: Large Biomes and Amplified only
                // on a server running vanilla's generator; SteelMC and
                // Pumpkin have none for them.
                use crate::ui::world_list::WorldType;
                let types: &[WorldType] = if matches!(
                    self.world_server.server.kind,
                    eternal_localserver::ServerKind::Fabric
                        | eternal_localserver::ServerKind::Paper
                ) {
                    &[
                        WorldType::Default,
                        WorldType::Superflat,
                        WorldType::LargeBiomes,
                        WorldType::Amplified,
                    ]
                } else {
                    &[WorldType::Default, WorldType::Superflat]
                };
                // A server switched away from one that offered it.
                if !types.contains(&self.create.opts.world_type()) {
                    self.create.opts.set_world_type(WorldType::Default);
                }
                let current = self.create.opts.world_type();
                let world_type = current.label();
                if push_button(
                    &mut elements,
                    &mut any_hovered,
                    cursor,
                    left,
                    y,
                    half,
                    btn_h,
                    gs,
                    &format!("World Type: {world_type}"),
                    true,
                ) && clicked
                {
                    let at = types.iter().position(|t| *t == current).unwrap_or(0);
                    let step = if input.shift { types.len() - 1 } else { 1 };
                    self.create
                        .opts
                        .set_world_type(types[(at + step) % types.len()]);
                }
                inert(
                    &mut elements,
                    &mut any_hovered,
                    left + half + COL_GAP * gs,
                    y,
                    half,
                    "Customize",
                );
                y += btn_h + row_gap;

                let rect = self.labelled_field(
                    &mut elements,
                    input,
                    "Seed for the world generator",
                    TextTarget::WorldSeed,
                    cx,
                    &mut y,
                    SEED_FIELD_W * gs,
                    LABEL_GAP * gs,
                    gs,
                    text_width_fn,
                );
                push_field_hint(
                    &mut elements,
                    &self.world_seed,
                    self.focused_field == Some(0),
                    rect[0],
                    rect[1],
                    rect[3],
                    fs,
                    gs,
                    "Leave blank for a random seed",
                );
                y += row_gap;

                let switch_w = SWITCH_W * gs;
                let switch_x = left + half * 2.0 + COL_GAP * gs - switch_w;
                let opts = self.create.opts;
                for (i, (label, on)) in [
                    ("Generate Structures", opts.generate_structures),
                    ("Bonus Chest", opts.bonus_chest),
                ]
                .into_iter()
                .enumerate()
                {
                    elements.push(MenuElement::Text {
                        x: left,
                        y: y + (btn_h - fs) / 2.0,
                        text: label.into(),
                        scale: fs,
                        color: WHITE,
                        centered: false,
                    });
                    if push_button(
                        &mut elements,
                        &mut any_hovered,
                        cursor,
                        switch_x,
                        y,
                        switch_w,
                        btn_h,
                        gs,
                        if on { "ON" } else { "OFF" },
                        true,
                    ) && clicked
                    {
                        if i == 0 {
                            self.create.opts.generate_structures = !on;
                        } else {
                            self.create.opts.bonus_chest = !on;
                        }
                    }
                    y += btn_h + LABEL_GAP * gs;
                }
            }
            CreateTab::More => {
                for label in ["Game Rules", "Experiments", "Data Packs"] {
                    inert(&mut elements, &mut any_hovered, opt_x, y, opt_w, label);
                    y += btn_h + row_gap;
                }
                // Eternal: server plugins, under vanilla's three. Eternal's
                // own run inside SteelMC only; Fabric mods and Paper plugins
                // come from Modrinth on the Server tab, so for those this
                // leads there.
                let kind = self.world_server.server.kind;
                let steel = kind == eternal_localserver::ServerKind::Steel;
                let label = match (kind, self.create.plugins.len()) {
                    // Vanilla's "..." for a button that opens a page.
                    (eternal_localserver::ServerKind::Paper, _) => "Server Plugins...".to_owned(),
                    (eternal_localserver::ServerKind::Fabric, _) => "Server Mods...".to_owned(),
                    (eternal_localserver::ServerKind::Pumpkin, _) => {
                        "Plugins (not on Pumpkin)".to_owned()
                    }
                    (_, 0) => "Plugins".to_owned(),
                    (_, n) => format!("Plugins ({n})"),
                };
                let enabled = kind != eternal_localserver::ServerKind::Pumpkin;
                if push_button(
                    &mut elements,
                    &mut any_hovered,
                    cursor,
                    opt_x,
                    y,
                    opt_w,
                    btn_h,
                    gs,
                    &label,
                    enabled,
                ) && clicked
                    && enabled
                {
                    self.create.tab = if steel {
                        CreateTab::Plugins
                    } else {
                        CreateTab::Server
                    };
                }
            }
            CreateTab::Server => {
                self.build_world_server_body(
                    &mut elements,
                    &mut any_hovered,
                    input,
                    cx,
                    y,
                    gs,
                    text_width_fn,
                    Screen::CreateWorld,
                    key_bindings,
                );
            }
            CreateTab::Plugins => {
                self.build_create_plugins_page(
                    &mut elements,
                    &mut any_hovered,
                    input,
                    cx,
                    tab_h + 10.0 * gs,
                    gs,
                );
            }
        }

        let footer_y = screen_h - footer_h + (footer_h - btn_h) / 2.0;
        let mut action = MenuAction::None;
        // Vanilla `CreateWorldScreen.keyPressed`: Enter creates the world.
        let enter_create = input.enter && self.focus.is_none();
        if (push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            cx - half - row_gap / 2.0,
            footer_y,
            half,
            btn_h,
            gs,
            "Create New World",
            true,
        ) || enter_create)
            && let Some(folder) = self.create_world(key_bindings)
        {
            // Vanilla `CreateWorldScreen.onCreate`: straight into the new
            // world, not back to the list.
            action = MenuAction::PlayWorld { folder };
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            cx + row_gap / 2.0,
            footer_y,
            half,
            btn_h,
            gs,
            "Cancel",
            true,
        ) {
            self.leave_create_world(key_bindings);
            return empty_result();
        }
        self.finish_focus(&ctx);

        MainMenuResult {
            elements,
            action,
            cursor_pointer: any_hovered,
            clicked_button: clicked && any_hovered,
        }
    }

    /// A caption over a text field, advancing `y` past both and returning the
    /// field's rect for hit-testing.
    #[allow(clippy::too_many_arguments)]
    fn labelled_field(
        &mut self,
        elements: &mut Vec<MenuElement>,
        input: &MenuInput,
        caption: &str,
        target: TextTarget,
        cx: f32,
        y: &mut f32,
        w: f32,
        label_gap: f32,
        gs: f32,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) -> [f32; 4] {
        let fs = common::FONT_SIZE * gs;
        let field_h = FIELD_H * gs;
        let x = cx - w / 2.0;
        elements.push(MenuElement::Text {
            x,
            y: *y,
            text: caption.into(),
            scale: fs,
            color: COL_DIM,
            centered: false,
        });
        *y += fs + label_gap;
        self.text_field(
            elements,
            target,
            0,
            input,
            x,
            *y,
            w,
            field_h,
            fs,
            gs,
            text_width_fn,
        );
        let rect = [x, *y, w, field_h];
        *y += field_h;
        rect
    }

    /// Back to whatever opened this: the list, or the title screen when there
    /// were no worlds to list.
    pub fn leave_create_world(&mut self, key_bindings: &KeyBindings) {
        let back = if self.world_list.worlds.is_empty() {
            Screen::Main
        } else {
            Screen::WorldList
        };
        self.set_screen(back, key_bindings);
    }

    /// Makes the world; its folder when it was made, to play it now.
    pub fn create_world(&mut self, key_bindings: &KeyBindings) -> Option<String> {
        // Vanilla `CreateWorldScreen`: a blank name is "New World", the
        // name its folder already falls back to.
        let name = match self.world_name.value().trim() {
            "" => "New World",
            name => name,
        };
        let (game_mode, hardcore) = self.create.mode.stored();
        let folder = self.world_list.available_folder_name(name);
        let summary = crate::ui::world_list::WorldSummary {
            name: name.to_owned(),
            folder: folder.clone(),
            last_played: 0,
            game_mode,
            hardcore,
            allow_commands: self.create.allow_commands(),
            difficulty: self.create.difficulty(),
            seed: self.world_seed.value().trim().to_owned(),
            opts: self.create.opts,
            server_plugins: self.chosen_server_plugins(),
            version: self.version.clone(),
            incompatible: false,
            extra: Default::default(),
        };
        // The list stays behind the world, for leaving it.
        self.set_screen(Screen::WorldList, key_bindings);
        match self.world_list.create(summary) {
            // Eternal: the world's server and the add-ons picked for it.
            Ok(_) => {
                self.finish_new_world_server(&folder);
                Some(folder)
            }
            Err(e) => {
                tracing::error!("Failed to create world: {e}");
                // Vanilla `selectWorld.access_failure`.
                self.world_list_error = Some((
                    "Failed to access world".to_owned(),
                    std::time::Instant::now(),
                ));
                None
            }
        }
    }

    /// Vanilla recomputes this per keystroke; per frame would stat the disk for
    /// an answer that only changes when the name does.
    pub fn refresh_target_folder(&mut self) {
        if self.create.folder_for != self.world_name.value() {
            self.create.folder_for = self.world_name.value().to_owned();
            self.create.folder = self
                .world_list
                .available_folder_name(&self.create.folder_for);
        }
    }
}

impl MainMenu {
    pub fn open_edit_world(
        &mut self,
        folder: String,
        gs: f32,
        wf: &dyn Fn(&str) -> f32,
        key_bindings: &KeyBindings,
    ) {
        let name = self.world_display_name(&folder);
        self.set_screen(Screen::EditWorld(folder), key_bindings);
        self.world_name
            .set_value(&name, (FORM_W - FIELD_TEXT_PAD) * gs, wf);
        self.focused_field = Some(0);
        self.world_name.set_focused(true);
    }

    /// Vanilla `EditWorldScreen`: rename plus a column of world-file actions,
    /// centred on the screen.
    pub fn build_edit_world(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let Some(folder) = self.screen_folder() else {
            return empty_result();
        };

        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let form_w = FORM_W * gs;
        let btn_h = common::BTN_H * gs;
        let field_h = FIELD_H * gs;
        let spacing = EDIT_SPACING * gs;
        let spacer = EDIT_SPACER * gs;
        let cursor = input.cursor;
        let clicked = input.clicked;

        if input.escape {
            self.set_screen(Screen::WorldList, key_bindings);
            return empty_result();
        }

        self.cycle_fields(input, 1);

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;

        let cx = common::gui_half_width(screen_w, gs);
        let form_x = cx - form_w / 2.0;
        let button = |elements: &mut Vec<MenuElement>,
                      hovered: &mut bool,
                      x: f32,
                      y: f32,
                      w: f32,
                      label: &str,
                      enabled: bool| {
            push_button(
                elements, hovered, cursor, x, y, w, btn_h, gs, label, enabled,
            )
        };

        // Eternal: a backup's outcome shows where the title is for a few
        // seconds (vanilla shows it as a toast).
        self.poll_world_backup();
        let (title, title_color) = self
            .world_notice()
            .unwrap_or_else(|| ("Edit World".into(), WHITE));
        elements.push(MenuElement::Text {
            x: cx,
            y: 15.0 * gs,
            text: title,
            scale: fs,
            color: title_color,
            centered: true,
        });

        // Spacer, label, field, five buttons, spacer, Save row.
        let column_h = spacer * 2.0 + fs + field_h + btn_h * 6.0 + spacing * 8.0;
        let mut y = common::gui_centered(screen_h, column_h / gs, gs) + spacer + spacing;

        self.labelled_field(
            &mut elements,
            input,
            "World Name",
            TextTarget::WorldName,
            cx,
            &mut y,
            form_w,
            spacing,
            gs,
            text_width_fn,
        );
        y += spacing;

        // Vanilla `EditWorldScreen`: Reset Icon deletes the icon, and is
        // enabled only while there is one. The next join takes a new one.
        let icon = self.saves_dir.join(&folder).join("icon.png");
        if button(
            &mut elements,
            &mut any_hovered,
            form_x,
            y,
            form_w,
            "Reset Icon",
            icon.is_file(),
        ) && clicked
        {
            if let Err(e) = std::fs::remove_file(&icon) {
                tracing::warn!("Resetting the world's icon: {e}");
                self.world_list_error = Some(("Failed to access world".into(), Instant::now()));
            }
            let key = format!("world/{folder}");
            self.world_icons.retain(|(k, ..)| *k != key);
            self.world_icons_uploaded = false;
        }
        y += btn_h + spacing;

        if button(
            &mut elements,
            &mut any_hovered,
            form_x,
            y,
            form_w,
            "Open World Folder",
            true,
        ) && clicked
        {
            let _ = open::that_detached(self.saves_dir.join(&folder));
        }
        y += btn_h + spacing;

        // Eternal: which server runs this world, its add-ons and configs.
        if button(
            &mut elements,
            &mut any_hovered,
            form_x,
            y,
            form_w,
            "Server Settings...",
            true,
        ) && clicked
        {
            self.open_world_server(folder.clone(), key_bindings);
            return empty_result();
        }
        y += btn_h + spacing;

        // Vanilla `EditWorldScreen.makeBackupAndShowToast`: the world zipped
        // into the game folder's `backups`.
        let backing_up = self.world_backup.is_some();
        if button(
            &mut elements,
            &mut any_hovered,
            form_x,
            y,
            form_w,
            if backing_up {
                "Backing Up..."
            } else {
                "Make Backup"
            },
            !backing_up,
        ) && clicked
        {
            let world = self.saves_dir.join(&folder);
            let backups = self.backups_dir();
            let name = folder.clone();
            self.world_backup = Some(super::bg_load::BgLoad::spawn(move || {
                backup_world(&world, &name, &backups)
            }));
        }
        y += btn_h + spacing;
        if button(
            &mut elements,
            &mut any_hovered,
            form_x,
            y,
            form_w,
            "Open Backups Folder",
            true,
        ) && clicked
        {
            let dir = self.backups_dir();
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = open::that_detached(&dir) {
                tracing::warn!("Opening the backups folder: {e}");
            }
        }
        y += btn_h + spacing;
        y += spacer + spacing;

        let gap = BTN_GAP * gs;
        let half = (form_w - gap) / 2.0;
        let name = self.world_name.value().trim().to_owned();
        let save_hit = button(
            &mut elements,
            &mut any_hovered,
            form_x,
            y,
            half,
            "Save",
            !name.is_empty(),
        );
        // Vanilla also saves on Enter while the name field is focused.
        let enter = self.focused_field == Some(0) && input.enter;
        if !name.is_empty() && ((save_hit && clicked) || enter) {
            if let Err(e) = self.world_list.rename(&folder, &name) {
                tracing::error!("Failed to rename world: {e}");
                self.world_list_error = Some(("Failed to access world".into(), Instant::now()));
            }
            self.set_screen(Screen::WorldList, key_bindings);
        }
        if button(
            &mut elements,
            &mut any_hovered,
            form_x + half + gap,
            y,
            half,
            "Cancel",
            true,
        ) && clicked
        {
            self.set_screen(Screen::WorldList, key_bindings);
        }

        // Eternal: the world's server plugins, read-only.
        self.push_edit_world_plugins(&mut elements, &folder, cx, y + btn_h + 8.0 * gs, gs);

        push_bottom_text(
            &mut elements,
            screen_w,
            screen_h,
            gs,
            &self.version,
            text_width_fn,
        );
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: clicked && any_hovered,
        }
    }

    pub fn build_confirm_delete_world(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let Some(folder) = self.screen_folder() else {
            return empty_result();
        };
        let warning = format!(
            "'{}' will be lost forever! (A long time!)",
            self.world_display_name(&folder)
        );
        let (result, choice) = self.build_confirm(
            screen_w,
            screen_h,
            input,
            text_width_fn,
            "Are you sure you want to delete this world?",
            &warning,
            "Delete",
        );
        if choice == Some(true) {
            if let Err(e) = self.world_list.delete(&folder) {
                tracing::error!("Failed to delete world: {e}");
                // Vanilla's `selectWorld.delete_failure`.
                self.world_list_error = Some(("Failed to delete world".into(), Instant::now()));
            }
            self.selected_world = None;
        }
        if choice.is_some() {
            self.set_screen(Screen::WorldList, key_bindings);
        }
        result
    }

    /// A world's display name, falling back to its folder if it has gone.
    pub fn world_display_name(&self, folder: &str) -> String {
        self.world_list
            .get(folder)
            .map_or_else(|| folder.to_owned(), |w| w.name.clone())
    }

    /// The folder of whichever world screen is showing.
    pub fn screen_folder(&self) -> Option<String> {
        match &self.screen {
            Screen::EditWorld(f) | Screen::ConfirmDeleteWorld(f) => Some(f.clone()),
            _ => None,
        }
    }
}

/// Eternal: each world's `icon.png` (vanilla `WorldSelectionList` reads it
/// as the row's picture), as RGBA for the menu's picture atlas. A missing,
/// unreadable or non-square icon is left out and the row keeps the
/// placeholder.
fn load_world_icons(saves: &std::path::Path, folders: &[String]) -> Vec<(String, Vec<u8>, u32)> {
    folders
        .iter()
        .filter_map(|folder| {
            let bytes = std::fs::read(saves.join(folder).join("icon.png")).ok()?;
            let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
                .ok()?
                .into_rgba8();
            let (w, h) = img.dimensions();
            // Vanilla takes only 64x64 icons.
            (w == 64 && h == 64).then(|| (format!("world/{folder}"), img.into_raw(), 64))
        })
        .collect()
}

impl MainMenu {
    /// The world icons for the picture atlas, once per visit to the list
    /// and again when a scan finds new ones.
    pub(super) fn world_icon_images(&mut self) -> Option<Vec<(String, Vec<u8>, u32)>> {
        if let Some(load) = &self.world_icon_load
            && let Some(icons) = load.poll()
        {
            self.world_icon_load = None;
            self.world_icons = icons;
            self.world_icons_uploaded = false;
        }
        if self.world_icons_uploaded || self.world_icons.is_empty() {
            return None;
        }
        self.world_icons_uploaded = true;
        Some(self.world_icons.clone())
    }

    /// The world has an icon in the picture atlas.
    fn world_has_icon(&self, folder: &str) -> bool {
        self.world_icons_uploaded
            && self
                .world_icons
                .iter()
                .any(|(key, ..)| key.strip_prefix("world/") == Some(folder))
    }
}

/// Eternal: vanilla `LevelStorageSource.makeWorldBackup`: the world's files
/// (but its `session.lock`) under its folder name, in
/// `<backups>/<date>_<folder>.zip`. The file name and size.
fn backup_world(
    world: &std::path::Path,
    folder: &str,
    backups: &std::path::Path,
) -> Result<(String, u64), String> {
    use std::io::Write as _;
    std::fs::create_dir_all(backups).map_err(|e| e.to_string())?;
    // A backup cut short (the game closed mid-zip) leaves its part behind.
    if let Ok(entries) = std::fs::read_dir(backups) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().ends_with(".zip.part") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let stamp = eternal_world::local_time::now();
    let base = format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}_{folder}",
        stamp.year(),
        u8::from(stamp.month()),
        stamp.day(),
        stamp.hour(),
        stamp.minute(),
        stamp.second()
    );
    let mut name = format!("{base}.zip");
    let mut n = 1;
    while backups.join(&name).exists() {
        name = format!("{base}_{n}.zip");
        n += 1;
    }
    let path = backups.join(&name);
    let temp = backups.join(format!("{name}.part"));
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(&temp).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
        let options = zip::write::SimpleFileOptions::default();
        let mut stack = vec![world.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                let p = entry.path();
                let kind = entry.file_type().map_err(|e| e.to_string())?;
                if skipped_in_backup(world, &p) {
                    continue;
                }
                if kind.is_dir() {
                    stack.push(p);
                    continue;
                }
                if !kind.is_file() || p.file_name().is_some_and(|n| n == "session.lock") {
                    continue;
                }
                let rel = p.strip_prefix(world).map_err(|e| e.to_string())?;
                let rel = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                zip.start_file(format!("{folder}/{rel}"), options)
                    .map_err(|e| e.to_string())?;
                let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
                zip.write_all(&bytes).map_err(|e| e.to_string())?;
            }
        }
        zip.finish()
            .map_err(|e| e.to_string())?
            .flush()
            .map_err(|e| e.to_string())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    pomme_dirs::rename_retrying(&temp, &path).map_err(|e| e.to_string())?;
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok((name, size))
}

/// Eternal: the world's own server install (`.server`) is backed up for
/// its settings, mods and configs, not what the game downloads again (the
/// server jar, its libraries and caches, its logs).
fn skipped_in_backup(world: &std::path::Path, path: &std::path::Path) -> bool {
    const SKIPPED: [&str; 6] = [
        "libraries",
        "versions",
        ".fabric",
        "cache",
        "logs",
        "server.jar",
    ];
    path.strip_prefix(world.join(".server"))
        .ok()
        .and_then(|rel| rel.components().next())
        .is_some_and(|first| rel_is_one_of(first.as_os_str(), &SKIPPED))
}

fn rel_is_one_of(name: &std::ffi::OsStr, names: &[&str]) -> bool {
    names.iter().any(|n| name == *n)
}

impl MainMenu {
    /// Vanilla's `backups` beside `saves`.
    fn backups_dir(&self) -> std::path::PathBuf {
        self.saves_dir
            .parent()
            .unwrap_or(&self.saves_dir)
            .join("backups")
    }

    /// Takes a finished backup: vanilla's "Backed up" with its size, or
    /// "Backup failed".
    fn poll_world_backup(&mut self) {
        let Some(result) = self.world_backup.as_ref().and_then(|b| b.poll()) else {
            return;
        };
        self.world_backup = None;
        match result {
            Ok((name, size)) => {
                tracing::info!("World backed up as {name}");
                // Vanilla `selectWorld.edit.backupCreated` and
                // `selectWorld.edit.backupSize`.
                self.world_list_note = Some((
                    format!("Backed up: {name} ({} MB)", size.div_ceil(1024 * 1024)),
                    Instant::now(),
                ));
            }
            Err(e) => {
                tracing::warn!("World backup failed: {e}");
                // Vanilla `selectWorld.edit.backupFailed`.
                self.world_list_error = Some(("Backup failed".into(), Instant::now()));
            }
        }
    }

    /// A world screen's recent outcome, for its title: an error in red, else
    /// good news in green, for 6 seconds.
    fn world_notice(&self) -> Option<(String, [f32; 4])> {
        let recent = |n: &Option<(String, Instant)>| {
            n.as_ref()
                .filter(|(_, at)| at.elapsed() < std::time::Duration::from_secs(6))
                .map(|(text, _)| text.clone())
        };
        recent(&self.world_list_error)
            .map(|t| (t, common::rgb(0xFF5555)))
            .or_else(|| recent(&self.world_list_note).map(|t| (t, common::rgb(0x55FF55))))
    }
}
