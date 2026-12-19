use eternal_render::renderer::pipelines::menu_overlay::MenuElement;

use super::common;
use super::common::WHITE;

const FULL_W: f32 = 204.0;
const HALF_W: f32 = 98.0;
const PADDING: f32 = 4.0;
const MENU_PADDING_TOP: f32 = 50.0;
/// How far the title sits above the grid's top, which is `MENU_PADDING_TOP`
/// above the first button.
const TITLE_ABOVE_GRID: f32 = MENU_PADDING_TOP - 40.0;

/// Eternal: the grid's top, putting its buttons in the middle of the screen
/// with the title its usual distance above them. Vanilla's `PauseScreen`
/// aligns the grid a quarter of the way down (`alignInRectangle(.., 0.5f,
/// 0.25f)`), leaving the menu high on the screen.
fn centered_grid_y(screen_h: f32, grid_h: f32, gs: f32) -> f32 {
    common::gui_centered(screen_h, grid_h / gs - MENU_PADDING_TOP, gs) - MENU_PADDING_TOP * gs
}

/// Which pause screen is showing. The pause menu is a small stack:
/// `Main` -> `Benchmark` -> `ChunkLoader`.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum PauseScreen {
    #[default]
    Main,
    Benchmark,
    ChunkLoader,
    /// Eternal: `ui/progress.rs`'s screens, drawn in the pause menu's place.
    Advancements,
    Statistics,
    /// F3+Esc: paused with no menu rendered (vanilla `pauseGame(true)`).
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PauseAction {
    None,
    Resume,
    Disconnect,
    Options,
    OpenBenchmark,
    StartFpsBenchmark,
    OpenChunkLoader,
    StartChunkLoad(u32),
    Back,
    // Eternal: the Advancements and Statistics screens.
    OpenAdvancements,
    OpenStatistics,
    // Eternal: the Friends screen, and Open to LAN (see `online`).
    OpenFriends,
    ToggleLan,
    /// Eternal: Share to Friends (`friends::sharing`).
    ToggleShare,
    /// Vanilla `menu.server_links`: the links the server sent.
    OpenServerLinks,
}

/// Eternal: the singleplayer button beside Friends: Open to LAN for a world
/// in this process, Share to Friends for one on its own server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostButton {
    Lan { open: bool },
    Share { on: bool },
}

impl HostButton {
    fn label(self) -> &'static str {
        match self {
            Self::Lan { open: false } => "Open to LAN",
            Self::Lan { open: true } => "Close to LAN",
            Self::Share { on: false } => "Share to Friends",
            Self::Share { on: true } => "Stop Sharing",
        }
    }

    fn action(self) -> PauseAction {
        match self {
            Self::Lan { .. } => PauseAction::ToggleLan,
            Self::Share { .. } => PauseAction::ToggleShare,
        }
    }
}

/// Eternal: the pause menu's keyboard focus, kept between frames: Tab and
/// Shift+Tab step through its buttons and Enter presses the focused
/// one, as in vanilla's `PauseScreen`.
#[derive(Default)]
pub struct PauseFocus {
    pub focus: Option<usize>,
    count: usize,
    next: usize,
    clicked: bool,
    activate: bool,
}

impl PauseFocus {
    /// Takes this frame's keys before the menu is built. Wrapping uses last
    /// frame's button count, which is stable while the menu shows.
    pub fn begin(&mut self, tab: bool, shift: bool, activate: bool, clicked: bool) {
        if tab && self.count > 0 {
            self.focus = Some(crate::ui::menu::helpers::step_ring(
                self.focus, self.count, shift,
            ));
        }
        self.next = 0;
        self.clicked = clicked;
        self.activate = activate;
    }

    fn end(&mut self) {
        self.count = self.next;
        if self.focus.is_some_and(|f| f >= self.count) {
            self.focus = None;
        }
    }

    /// A pause button: pressed by a click on it, or by Enter while
    /// it has the focus, which draws it hovered.
    #[allow(clippy::too_many_arguments)]
    fn button(
        &mut self,
        elements: &mut Vec<MenuElement>,
        cursor: (f32, f32),
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        gs: f32,
        fs: f32,
        label: &str,
        enabled: bool,
    ) -> bool {
        let index = self.next;
        self.next += 1;
        let focused = self.focus == Some(index);
        let over = common::hit_test(cursor, [x, y, w, h]);
        let at = if focused && !over {
            (x + w / 2.0, y + h / 2.0)
        } else {
            cursor
        };
        let hovered = common::push_button(elements, at, x, y, w, h, gs, fs, label, enabled);
        (over && hovered && self.clicked) || (focused && self.activate && enabled)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_pause_menu(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    clicked: bool,
    gs: f32,
    screen: PauseScreen,
    server_rd: u32,
    singleplayer: bool,
    dev_tools: bool,
    host: HostButton,
    server_links: bool,
    focus: &mut PauseFocus,
) -> PauseAction {
    match screen {
        // The F3+Esc pause renders nothing; update_game skips building it.
        PauseScreen::Hidden => PauseAction::None,
        // Eternal: drawn by `ui/progress.rs` instead.
        PauseScreen::Advancements | PauseScreen::Statistics => PauseAction::None,
        PauseScreen::Main => build_main(
            elements,
            screen_w,
            screen_h,
            cursor,
            gs,
            singleplayer,
            dev_tools,
            host,
            server_links,
            focus,
        ),
        PauseScreen::Benchmark => build_submenu(
            elements,
            screen_w,
            screen_h,
            cursor,
            clicked,
            gs,
            "Benchmark",
            None,
            &[
                ("FPS / Frametime", PauseAction::StartFpsBenchmark),
                ("Chunk Loader", PauseAction::OpenChunkLoader),
                ("Back", PauseAction::Back),
            ],
        ),
        PauseScreen::ChunkLoader => {
            let subtitle = if server_rd > 0 {
                format!("Server render distance: {server_rd}")
            } else {
                "Server render distance: unknown".to_string()
            };
            build_submenu(
                elements,
                screen_w,
                screen_h,
                cursor,
                clicked,
                gs,
                "Chunk Loader",
                Some(&subtitle),
                &[
                    ("Render Distance 8", PauseAction::StartChunkLoad(8)),
                    ("Render Distance 16", PauseAction::StartChunkLoad(16)),
                    ("Render Distance 24", PauseAction::StartChunkLoad(24)),
                    ("Render Distance 32", PauseAction::StartChunkLoad(32)),
                    ("Back", PauseAction::Back),
                ],
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_main(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    gs: f32,
    singleplayer: bool,
    dev_tools: bool,
    host: HostButton,
    server_links: bool,
    focus: &mut PauseFocus,
) -> PauseAction {
    let mut action = PauseAction::None;
    let fs = common::FONT_SIZE * gs;

    common::push_menu_background(elements, screen_w, screen_h);

    let full_w = FULL_W * gs;
    let half_w = HALF_W * gs;
    let btn_h = common::BTN_H * gs;
    let pad = PADDING * gs;
    let top_pad = MENU_PADDING_TOP * gs;

    let grid_w = (half_w + pad) * 2.0 + pad * 2.0;
    // Eternal: one row fewer, without Give Feedback and Report Bugs.
    let grid_h = (top_pad + btn_h) + 4.0 * (pad + btn_h);

    let grid_x = common::gui_centered(screen_w, grid_w / gs, gs);
    let grid_y = centered_grid_y(screen_h, grid_h, gs);

    let col1_x = grid_x + pad;
    let col2_x = col1_x + half_w + pad * 2.0;
    let full_x = col1_x;

    let row_y = |row: u32| -> f32 { grid_y + top_pad + row as f32 * (btn_h + pad) };

    elements.push(MenuElement::Text {
        x: common::gui_half_width(screen_w, gs),
        y: grid_y - TITLE_ABOVE_GRID * gs,
        text: "Game Menu".into(),
        scale: fs,
        color: WHITE,
        centered: true,
    });

    if focus.button(
        elements,
        cursor,
        full_x,
        row_y(0),
        full_w,
        btn_h,
        gs,
        fs,
        "Back to Game",
        true,
    ) {
        action = PauseAction::Resume;
    }

    // Eternal: both open their screens (`ui/progress.rs`).
    if focus.button(
        elements,
        cursor,
        col1_x,
        row_y(1),
        half_w,
        btn_h,
        gs,
        fs,
        "Advancements",
        true,
    ) {
        action = PauseAction::OpenAdvancements;
    }
    if focus.button(
        elements,
        cursor,
        col2_x,
        row_y(1),
        half_w,
        btn_h,
        gs,
        fs,
        "Statistics",
        true,
    ) {
        action = PauseAction::OpenStatistics;
    }

    // Eternal: Options takes the whole row unless developer tools put
    // Benchmark beside it.
    let options_w = if dev_tools { half_w } else { full_w };
    if focus.button(
        elements,
        cursor,
        col1_x,
        row_y(2),
        options_w,
        btn_h,
        gs,
        fs,
        "Settings...",
        true,
    ) {
        action = PauseAction::Options;
    }
    if dev_tools
        && focus.button(
            elements,
            cursor,
            col2_x,
            row_y(2),
            half_w,
            btn_h,
            gs,
            fs,
            "Benchmark",
            true,
        )
    {
        action = PauseAction::OpenBenchmark;
    }

    // Eternal: Friends, and in singleplayer Open to LAN (vanilla's
    // `menu.shareToLan`, here also for friends on the network).
    // Vanilla `PauseScreen`: "Server Links..." beside it when the server
    // sent links.
    let links = !singleplayer && server_links;
    let friends_w = if singleplayer || links {
        half_w
    } else {
        full_w
    };
    let friends_x = if singleplayer || links {
        col2_x
    } else {
        col1_x
    };
    if links
        && focus.button(
            elements,
            cursor,
            col1_x,
            row_y(3),
            half_w,
            btn_h,
            gs,
            fs,
            "Server Links...",
            true,
        )
    {
        action = PauseAction::OpenServerLinks;
    }
    if singleplayer
        && focus.button(
            elements,
            cursor,
            col1_x,
            row_y(3),
            half_w,
            btn_h,
            gs,
            fs,
            host.label(),
            true,
        )
    {
        action = host.action();
    }
    if focus.button(
        elements,
        cursor,
        friends_x,
        row_y(3),
        friends_w,
        btn_h,
        gs,
        fs,
        "Friends",
        true,
    ) {
        action = PauseAction::OpenFriends;
    }

    // Vanilla `menu.returnToMenu` on a local server.
    let leave_label = if singleplayer {
        "Save and Quit to Title"
    } else {
        "Disconnect"
    };
    if focus.button(
        elements,
        cursor,
        full_x,
        row_y(4),
        full_w,
        btn_h,
        gs,
        fs,
        leave_label,
        true,
    ) {
        action = PauseAction::Disconnect;
    }

    focus.end();
    action
}

/// A simple centered column of full-width buttons under a title, used by the
/// benchmark sub-screens.
#[allow(clippy::too_many_arguments)]
fn build_submenu(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    clicked: bool,
    gs: f32,
    title: &str,
    subtitle: Option<&str>,
    items: &[(&str, PauseAction)],
) -> PauseAction {
    let mut action = PauseAction::None;
    let fs = common::FONT_SIZE * gs;

    common::push_menu_background(elements, screen_w, screen_h);

    let full_w = FULL_W * gs;
    let btn_h = common::BTN_H * gs;
    let pad = PADDING * gs;
    let top_pad = MENU_PADDING_TOP * gs;

    let n = items.len() as f32;
    let grid_h = top_pad + n * btn_h + (n - 1.0).max(0.0) * pad;
    let grid_y = centered_grid_y(screen_h, grid_h, gs);
    let x = common::gui_centered(screen_w, FULL_W, gs);

    let title_y = grid_y - TITLE_ABOVE_GRID * gs;
    elements.push(MenuElement::Text {
        x: common::gui_half_width(screen_w, gs),
        y: title_y,
        text: title.into(),
        scale: fs,
        color: WHITE,
        centered: true,
    });
    if let Some(sub) = subtitle {
        elements.push(MenuElement::Text {
            x: common::gui_half_width(screen_w, gs),
            y: title_y + fs * 1.4,
            text: sub.into(),
            scale: fs * 0.8,
            color: [0.7, 0.74, 0.8, 1.0],
            centered: true,
        });
    }

    for (i, (label, item_action)) in items.iter().enumerate() {
        let y = grid_y + top_pad + i as f32 * (btn_h + pad);
        if common::push_button(elements, cursor, x, y, full_w, btn_h, gs, fs, label, true)
            && clicked
        {
            action = *item_action;
        }
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(server_links: bool, singleplayer: bool) -> Vec<String> {
        let mut elements = Vec::new();
        build_pause_menu(
            &mut elements,
            854.0,
            480.0,
            (-1.0, -1.0),
            false,
            2.0,
            PauseScreen::Main,
            12,
            singleplayer,
            false,
            HostButton::Lan { open: false },
            server_links,
            &mut PauseFocus::default(),
        );
        elements
            .iter()
            .filter_map(|e| match e {
                MenuElement::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn frame(focus: &mut PauseFocus, tab: bool, activate: bool) -> PauseAction {
        focus.begin(tab, false, activate, false);
        build_pause_menu(
            &mut Vec::new(),
            854.0,
            480.0,
            (-1.0, -1.0),
            false,
            2.0,
            PauseScreen::Main,
            12,
            false,
            false,
            HostButton::Lan { open: false },
            false,
            focus,
        )
    }

    #[test]
    fn tab_and_enter_press_the_focused_button() {
        let mut focus = PauseFocus::default();
        // The first frame counts the buttons; Tab then steps through them.
        assert_eq!(frame(&mut focus, false, false), PauseAction::None);
        assert_eq!(frame(&mut focus, true, false), PauseAction::None);
        assert_eq!(focus.focus, Some(0));
        assert_eq!(frame(&mut focus, true, false), PauseAction::None);
        assert_eq!(
            frame(&mut focus, false, true),
            PauseAction::OpenAdvancements
        );
        // Enter with nothing focused presses nothing.
        let mut idle = PauseFocus::default();
        assert_eq!(frame(&mut idle, false, false), PauseAction::None);
        assert_eq!(frame(&mut idle, false, true), PauseAction::None);
    }

    #[test]
    fn server_links_show_only_in_multiplayer_when_sent() {
        assert!(labels(true, false).iter().any(|l| l == "Server Links..."));
        assert!(!labels(false, false).iter().any(|l| l == "Server Links..."));
        assert!(!labels(true, true).iter().any(|l| l == "Server Links..."));
        assert!(labels(true, false).iter().any(|l| l == "Friends"));
    }
}
