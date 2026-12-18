//! The launcher window: its own title bar over the painted backdrop, the
//! account at the top right, the game's servers and worlds as cards, and
//! the one button that installs, updates or plays the game.
//!
//! While the game runs the launcher gets out of the way: its window closes
//! and opens again when the game exits, the way Prism Launcher hides its
//! window. GPUI can't hide a window on Linux (`App::hide` does nothing
//! there), but the app outlives its windows (`QuitMode::Explicit`), so the
//! same `Launcher` comes back in a new window. With "Show the game log while
//! playing" on, the window stays and shows the game's log instead.

use std::borrow::Cow;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, App, Bounds, ClipboardItem, Context, Div, Entity, FontWeight, Image,
    ImageFormat, MouseButton, ObjectFit, QuitMode, SharedString, Stateful, Subscription, Window,
    WindowBounds, WindowDecorations, WindowId, WindowOptions, deferred, div, img,
    linear_color_stop, linear_gradient, px, rgb, rgba, size, svg,
};
use pomme_auth::AuthAccount;

use crate::assets::{self, DISPLAY_FONT_FAMILY, FONT_FAMILY};
use crate::capture::Exit;
use crate::game::{self, State};
use crate::log_view::{LogView, LogViewEvent};
use crate::settings::Settings;
use crate::theme::{
    ACCENT, ACCENT_DARK, ACCENT_HOVER, BACKGROUND, BUTTON, BUTTON_HOVER, DANGER, MUTED, PANEL,
    RADIUS, SEPARATOR, SUCCESS, TEXT, TOOLBAR, alpha, border, hover_wash,
};

const WIDTH: f32 = 1280.;
const HEIGHT: f32 = 800.;
const TITLE_BAR: f32 = 38.;
/// `assets::BRAND`'s 1004x212, halved.
const LOGO_SIZE: [f32; 2] = [502., 106.];

pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    None,
    Account,
    Settings,
}

enum Busy {
    Idle,
    Installing(Arc<Mutex<pomme_install::Progress>>),
    Launching,
    Running,
}

enum SignIn {
    Hidden,
    Waiting,
    Code { code: String, url: String },
    Failed(String),
}

struct Launcher {
    settings: Settings,
    state: State,
    accounts: Vec<AuthAccount>,
    menu: Menu,
    busy: Busy,
    sign_in: SignIn,
    sign_in_task: Option<tokio::task::JoinHandle<()>>,
    /// The last thing worth telling: what went wrong, or what happened.
    status: Option<(SharedString, bool)>,
    background: Arc<Image>,
    brand: Arc<Image>,
    /// The launcher's window; `None` while it's hidden for the game.
    window: Option<AnyWindowHandle>,
    /// The game log, and whether it fills the window.
    log: Entity<LogView>,
    log_open: bool,
    _log_events: Subscription,
    /// The window was closed while the game ran: quit once it exits.
    quit_after_game: bool,
    /// Eternal: the newest release on the server, for a player's install.
    release: Option<game::Release>,
    /// Eternal: the release check is still running.
    checking: bool,
}

impl Launcher {
    fn new(cx: &mut Context<Self>) -> Self {
        let log = cx.new(LogView::new);
        let log_events = cx.subscribe(&log, |this, _, event, cx| match event {
            LogViewEvent::Close => {
                this.log_open = false;
                cx.notify();
            }
            LogViewEvent::Play => {
                // Playing opens it again when the setting says so.
                this.log_open = false;
                this.primary(cx);
            }
        });
        let mut launcher = Self {
            settings: Settings::load(),
            state: game::state(),
            accounts: Vec::new(),
            menu: Menu::None,
            busy: Busy::Idle,
            sign_in: SignIn::Hidden,
            sign_in_task: None,
            status: None,
            background: Arc::new(Image::from_bytes(
                ImageFormat::Jpeg,
                assets::BACKGROUND.to_vec(),
            )),
            brand: Arc::new(Image::from_bytes(ImageFormat::Png, assets::BRAND.to_vec())),
            window: None,
            log,
            log_open: false,
            _log_events: log_events,
            quit_after_game: false,
            release: None,
            checking: false,
        };
        launcher.refresh();
        launcher.check_release(cx);
        launcher
    }

    /// Eternal: asks the server for its newest release, in the background.
    fn check_release(&mut self, cx: &mut Context<Self>) {
        if self.checking || !game::takes_releases() {
            return;
        }
        self.checking = true;
        let task = runtime().spawn(game::latest_release());
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.checking = false;
                match result {
                    Ok(release) => this.release = release,
                    Err(e) => this.say(format!("Couldn't check for updates: {e}"), true),
                }
                this.refresh();
                cx.notify();
            });
        })
        .detach();
    }

    /// Rereads what the game may have changed: its install and accounts.
    fn refresh(&mut self) {
        self.state = game::state_with(self.release.as_ref());
        self.accounts = crate::accounts::all();
        let known = |uuid: &String| self.accounts.iter().any(|a| &a.uuid == uuid);
        if !self.settings.account.as_ref().is_some_and(known) {
            self.settings.account = self.accounts.last().map(|a| a.uuid.clone());
        }
    }

    fn account(&self) -> Option<&AuthAccount> {
        let uuid = self.settings.account.as_ref()?;
        self.accounts.iter().find(|a| &a.uuid == uuid)
    }

    fn say(&mut self, text: impl Into<SharedString>, error: bool) {
        self.status = Some((text.into(), error));
    }

    fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.menu = if self.menu == menu { Menu::None } else { menu };
        cx.notify();
    }

    // ---- the big button ----

    fn primary(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.busy, Busy::Idle) {
            return;
        }
        self.refresh();
        match self.state {
            State::NotInstalled | State::UpdateAvailable { .. } => self.install(cx),
            State::Ready(_) => self.play(cx),
            State::NoBuild if game::takes_releases() => {
                self.say("Looking for the newest Eternal Client…", false);
                self.check_release(cx);
            }
            State::NoBuild => self.say(
                "There's no game build to install yet: run scripts/install.sh in the \
                 Eternal Client folder.",
                true,
            ),
        }
        cx.notify();
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        let progress = Arc::new(Mutex::new(pomme_install::Progress::default()));
        self.busy = Busy::Installing(progress.clone());
        self.status = None;
        let task = runtime().spawn(game::install(progress, self.release.clone()));
        cx.spawn(async move |this, cx| {
            // Repaint the progress bar until the install ends.
            let ticker = this.clone();
            let mut ticks = cx.background_executor().timer(Duration::from_millis(100));
            loop {
                if task.is_finished() {
                    break;
                }
                ticks.await;
                ticks = cx.background_executor().timer(Duration::from_millis(100));
                let _ = ticker.update(cx, |_, cx| cx.notify());
            }
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.busy = Busy::Idle;
                this.refresh();
                match result {
                    Ok(()) => this.say("Eternal Client is installed and up to date.", false),
                    Err(e) => this.say(e, true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        self.busy = Busy::Launching;
        self.status = None;
        let account = self.settings.account.clone();
        let close = self.settings.close_on_play;
        self.log.update(cx, |log, cx| log.start(cx));
        self.log_open = self.settings.show_log && !close;
        let task = runtime().spawn(async move {
            let mut args = Vec::new();
            // The game restores the account from the credential store itself;
            // this only says which one. Refreshing it here first means an
            // expired sign-in shows up in the launcher, not in the game.
            if let Some(uuid) = account {
                match crate::accounts::fresh(uuid).await {
                    Some(a) => args.extend(["--account".into(), a.uuid]),
                    None => return Err("Your Microsoft sign-in expired; sign in again.".into()),
                }
            }
            // Quitting at once leaves nothing to read pipes: the game writes
            // its log file itself then.
            if close {
                game::launch(&args).map(|_| None)
            } else {
                game::launch_captured(&args).map(Some)
            }
            .map_err(|e| format!("Couldn't start the game: {e}"))
        });
        cx.spawn(async move |this, cx| {
            let started = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let capture = match started {
                Ok(Some(capture)) => capture,
                Ok(None) => {
                    cx.update(|cx| cx.quit());
                    return;
                }
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.busy = Busy::Idle;
                        this.log_open = false;
                        this.log.update(cx, |log, cx| log.failed(&e, cx));
                        this.say(e, true);
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| this.game_started(cx));
            // Hand the game's output to the log a batch at a time, until it
            // exits.
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let batch = capture.drain();
                let running = this.update(cx, |this, cx| {
                    this.log.update(cx, |log, cx| log.append(batch.lines, cx));
                    match batch.exit {
                        Some(exit) => {
                            this.game_exited(exit, cx);
                            false
                        }
                        None => true,
                    }
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn game_started(&mut self, cx: &mut Context<Self>) {
        self.busy = Busy::Running;
        self.log.update(cx, |log, cx| log.running(cx));
        if !self.log_open {
            self.hide(cx);
        }
        cx.notify();
    }

    fn game_exited(&mut self, exit: Exit, cx: &mut Context<Self>) {
        self.busy = Busy::Idle;
        self.refresh();
        if exit.success {
            self.status = None;
        } else {
            self.say(
                format!(
                    "The game crashed ({}). Its log is {}.",
                    exit.description,
                    game::log_path().display()
                ),
                true,
            );
            // What went wrong is in the log: show it.
            self.log_open = true;
        }
        self.log.update(cx, |log, cx| log.finish(exit, cx));
        if self.quit_after_game {
            cx.quit();
            return;
        }
        if self.window.is_none() {
            let launcher = cx.entity();
            cx.defer(move |cx| open_window(launcher, false, cx));
        }
        cx.notify();
    }

    /// Takes the window off the screen while the game runs.
    fn hide(&mut self, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        if let Some(window) = self.window.take() {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    /// A window closed: the launcher's own, from its close button or the
    /// desktop (not [`Self::hide`], which forgets it first).
    fn window_closed(&mut self, id: WindowId, cx: &mut Context<Self>) {
        if self.window.is_none_or(|w| w.window_id() != id) {
            return;
        }
        self.window = None;
        if matches!(self.busy, Busy::Launching | Busy::Running) {
            // Quitting now would leave the game's output with nobody to read
            // it; stay, hidden, until the game exits.
            self.quit_after_game = true;
        } else {
            cx.quit();
        }
    }

    // ---- accounts ----

    fn start_sign_in(&mut self, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        self.sign_in = SignIn::Waiting;
        let code = Arc::new(Mutex::new(None::<(String, String)>));
        let sink = code.clone();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        self.sign_in_task = Some(runtime().spawn(async move {
            let result = crate::accounts::sign_in(move |code, url| {
                *sink
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((code, url));
            })
            .await;
            let _ = done_tx.send(result);
        }));
        cx.spawn(async move |this, cx| {
            let mut done = done_rx;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                if let Some((c, url)) = code
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take()
                {
                    let _ = this.update(cx, |this, cx| {
                        if matches!(this.sign_in, SignIn::Waiting) {
                            this.sign_in = SignIn::Code { code: c, url };
                            cx.notify();
                        }
                    });
                }
                match done.try_recv() {
                    Ok(result) => {
                        let _ = this.update(cx, |this, cx| {
                            this.sign_in_task = None;
                            match result {
                                Ok(account) => {
                                    this.sign_in = SignIn::Hidden;
                                    this.settings.account = Some(account.uuid.clone());
                                    this.settings.save();
                                    this.refresh();
                                    this.say(format!("Signed in as {}.", account.username), false);
                                }
                                Err(e) => this.sign_in = SignIn::Failed(e),
                            }
                            cx.notify();
                        });
                        return;
                    }
                    Err(tokio::sync::oneshot::error::TryRecvError::Closed) => return,
                    Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        if let Some(task) = self.sign_in_task.take() {
            task.abort();
        }
        self.sign_in = SignIn::Hidden;
        cx.notify();
    }

    fn select_account(&mut self, uuid: String, cx: &mut Context<Self>) {
        self.settings.account = Some(uuid);
        self.settings.save();
        self.menu = Menu::None;
        cx.notify();
    }

    fn sign_out(&mut self, cx: &mut Context<Self>) {
        if let Some(uuid) = self.settings.account.take() {
            crate::accounts::remove(&uuid);
        }
        self.refresh();
        self.settings.save();
        self.menu = Menu::None;
        cx.notify();
    }

    // ---- pieces of the view ----

    fn title_bar(&self) -> Div {
        div()
            .h(px(TITLE_BAR))
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .pl_4()
            .pr_1p5()
            .bg(alpha(TOOLBAR, 0xf0))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .child(
                div()
                    .text_size(px(15.))
                    .text_color(rgb(TEXT))
                    .child(crate_name()),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        window_button("minimize", "icons/minimize.svg", false)
                            .on_click(|_, window, _| window.minimize_window()),
                    )
                    .child(
                        // `window_closed` quits, or waits for the game.
                        window_button("close", "icons/close.svg", true)
                            .on_click(|_, window, _| window.remove_window()),
                    ),
            )
    }

    /// The logo at half its pixel size: whole source pixels on a 2x
    /// display, an even 2x2 average on a 1x one.
    fn logo(&self) -> Div {
        div().child(
            img(self.brand.clone())
                .w(px(LOGO_SIZE[0]))
                .h(px(LOGO_SIZE[1])),
        )
    }

    fn account_box(&self, cx: &mut Context<Self>) -> Div {
        let (name, detail) = match self.account() {
            Some(a) => (a.username.clone(), "Microsoft account".to_string()),
            None => (
                "Sign in".to_string(),
                "Play online with a Microsoft account".to_string(),
            ),
        };
        div()
            .flex()
            .flex_col()
            .items_end()
            .gap_1p5()
            .child(
                div()
                    .relative()
                    .child(dropdown("account", &name, 270.).on_click(cx.listener(
                        |this, _, _, cx| {
                            if this.accounts.is_empty() {
                                this.start_sign_in(cx);
                            } else {
                                this.toggle_menu(Menu::Account, cx);
                            }
                        },
                    )))
                    .when(self.menu == Menu::Account, |d| {
                        d.child(deferred(
                            div()
                                .absolute()
                                .top(px(52.))
                                .right_0()
                                .child(self.account_menu(cx)),
                        ))
                    }),
            )
            .child(
                div()
                    .px_2p5()
                    .py_0p5()
                    .rounded(px(RADIUS))
                    .bg(alpha(BACKGROUND, 0xb8))
                    .text_size(px(14.))
                    .text_color(rgb(MUTED))
                    .child(detail),
            )
    }

    fn account_menu(&self, cx: &mut Context<Self>) -> Div {
        let mut menu = menu_panel(270.);
        for account in &self.accounts {
            let uuid = account.uuid.clone();
            let selected = self.settings.account.as_ref() == Some(&account.uuid);
            menu = menu.child(
                menu_item(
                    SharedString::from(format!("account-{}", account.uuid)),
                    &account.username,
                    selected,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select_account(uuid.clone(), cx))),
            );
        }
        menu.child(menu_divider())
            .child(
                menu_item("add-account", "Add a Microsoft account", false)
                    .on_click(cx.listener(|this, _, _, cx| this.start_sign_in(cx))),
            )
            .when(self.account().is_some(), |menu| {
                let name = self
                    .account()
                    .map(|a| a.username.clone())
                    .unwrap_or_default();
                menu.child(
                    menu_item("sign-out", &format!("Sign out of {name}"), false)
                        .on_click(cx.listener(|this, _, _, cx| this.sign_out(cx))),
                )
            })
    }

    fn settings_menu(&self, cx: &mut Context<Self>) -> Div {
        let on_off = |on: bool| if on { "On" } else { "Off" };
        // While the game runs the launcher hides; these two are the other
        // ways, so one turns the other off.
        menu_panel(400.)
            .child(
                menu_item_with(
                    "show-log",
                    "Show the game log while playing",
                    on_off(self.settings.show_log),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.show_log = !this.settings.show_log;
                    if this.settings.show_log {
                        this.settings.close_on_play = false;
                    }
                    this.settings.save();
                    cx.notify();
                })),
            )
            .child(
                menu_item_with(
                    "close-on-play",
                    "Close the launcher when the game starts",
                    on_off(self.settings.close_on_play),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.close_on_play = !this.settings.close_on_play;
                    if this.settings.close_on_play {
                        this.settings.show_log = false;
                    }
                    this.settings.save();
                    cx.notify();
                })),
            )
            .when(self.log.read(cx).has_log(), |menu| {
                menu.child(
                    menu_item("view-log", "Show the last game log", false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.menu = Menu::None;
                            this.log_open = true;
                            cx.notify();
                        },
                    )),
                )
            })
            .child(menu_divider())
            .child(
                menu_item("repair", "Repair game files", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.menu = Menu::None;
                        if matches!(this.busy, Busy::Idle) {
                            this.install(cx);
                        }
                        cx.notify();
                    },
                )),
            )
            .child(
                menu_item("open-folder", "Open the game folder", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.menu = Menu::None;
                        let _ = open::that_detached(pomme_dirs::layout().default_profile());
                        cx.notify();
                    },
                )),
            )
            .child(
                menu_item("open-plugins", "Open the plugins folder", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.menu = Menu::None;
                        // The game loads native plugins from here at start.
                        let plugins = pomme_dirs::layout().default_profile().join("plugins");
                        let _ = std::fs::create_dir_all(&plugins);
                        let _ = open::that_detached(plugins);
                        cx.notify();
                    },
                )),
            )
            .child(
                menu_item("open-log", "Open the game log file", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.menu = Menu::None;
                        let _ = open::that_detached(game::log_path());
                        cx.notify();
                    },
                )),
            )
    }

    fn play_area(&self, cx: &mut Context<Self>) -> Div {
        let (label, enabled) = match (&self.busy, &self.state) {
            (Busy::Installing(p), _) => {
                let p = p
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                (format!("INSTALLING  {:.0}%", p.fraction() * 100.), false)
            }
            (Busy::Launching, _) => ("STARTING…".into(), false),
            (Busy::Running, _) => ("RUNNING".into(), false),
            (Busy::Idle, State::NotInstalled | State::NoBuild) => ("INSTALL".into(), true),
            (Busy::Idle, State::UpdateAvailable { .. }) => ("UPDATE".into(), true),
            (Busy::Idle, State::Ready(_)) => ("PLAY".into(), true),
        };
        let button = div()
            .flex()
            .h(px(66.))
            .w(px(340.))
            .rounded(px(RADIUS))
            .overflow_hidden()
            .border_1()
            .border_color(border())
            .shadow_lg()
            .child(
                div()
                    .id("primary")
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(ACCENT))
                    .font_family(DISPLAY_FONT_FAMILY)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(25.))
                    .text_color(rgb(TEXT))
                    .when(enabled, |d| {
                        d.cursor_pointer().hover(|d| d.bg(rgb(ACCENT_HOVER)))
                    })
                    .when(!enabled, |d| d.opacity(0.85))
                    .child(label)
                    .on_click(cx.listener(|this, _, _, cx| this.primary(cx))),
            )
            .child(
                div()
                    .id("settings")
                    .w(px(64.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(ACCENT_DARK))
                    .border_l_1()
                    .border_color(border())
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(ACCENT)))
                    .child(
                        svg()
                            .path("icons/gear.svg")
                            .size(px(24.))
                            .text_color(rgb(TEXT)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_menu(Menu::Settings, cx))),
            );

        let below: Div = match &self.busy {
            Busy::Installing(p) => {
                let p = p
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .w(px(340.))
                    .child(
                        div()
                            .h(px(6.))
                            .w_full()
                            .rounded_full()
                            .bg(alpha(SEPARATOR, 0xff))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(rgb(ACCENT_HOVER))
                                    .w(px(340. * p.fraction().clamp(0., 1.))),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(rgb(MUTED))
                            .child(p.status),
                    )
            }
            _ => {
                let version = match &self.state {
                    State::Ready(b) => format!("Game Version: {}", b.label()),
                    State::UpdateAvailable { installed, staged } => {
                        format!("Game Version: {} → {}", installed.version, staged.label())
                    }
                    State::NotInstalled => "Not installed yet".into(),
                    State::NoBuild if self.checking => "Checking for the newest build…".into(),
                    State::NoBuild => "No game build staged".into(),
                };
                div()
                    .flex()
                    .gap_3()
                    .text_size(px(15.))
                    .text_color(rgb(MUTED))
                    .child(version)
                    .child(format!("·  Minecraft {}", game::newest_version()))
            }
        };

        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(
                div()
                    .relative()
                    .child(button)
                    .when(self.menu == Menu::Settings, |d| {
                        d.child(deferred(
                            div()
                                .absolute()
                                .bottom(px(72.))
                                .right_0()
                                .child(self.settings_menu(cx)),
                        ))
                    }),
            )
            .child(below)
            .when_some(self.status.clone(), |d, (text, error)| {
                d.child(
                    div()
                        .max_w(px(560.))
                        .text_size(px(14.))
                        .text_color(rgb(if error { DANGER } else { SUCCESS }))
                        .child(text),
                )
            })
    }

    fn sign_in_dialog(&self, cx: &mut Context<Self>) -> Option<Div> {
        let body: Div = match &self.sign_in {
            SignIn::Hidden => return None,
            SignIn::Waiting => div()
                .text_size(px(16.))
                .text_color(rgb(MUTED))
                .child("Asking Microsoft for a sign-in code…"),
            SignIn::Code { code, url } => {
                let (copy_code, open_url) = (code.clone(), url.clone());
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_size(px(16.))
                            .text_color(rgb(MUTED))
                            .child(format!("Go to {url} and enter this code:")),
                    )
                    .child(
                        div()
                            .text_size(px(40.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(TEXT))
                            .child(code.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(pill("open-page", "Open the page", true).on_click(
                                move |_, _, _| {
                                    let _ = open::that_detached(&open_url);
                                },
                            ))
                            .child(pill("copy-code", "Copy the code", false).on_click(
                                move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_code.clone(),
                                    ))
                                },
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(rgb(MUTED))
                            .child("This window carries on by itself once you're signed in."),
                    )
            }
            SignIn::Failed(e) => div()
                .text_size(px(16.))
                .text_color(rgb(DANGER))
                .child(e.clone()),
        };
        let closing = if matches!(self.sign_in, SignIn::Failed(_)) {
            "Close"
        } else {
            "Cancel"
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x000000a0))
                .occlude()
                .child(
                    div()
                        .w(px(500.))
                        .p_8()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .rounded(px(RADIUS))
                        .bg(alpha(PANEL, 0xf8))
                        .border_1()
                        .border_color(border())
                        .shadow_lg()
                        .child(
                            div()
                                .font_family(DISPLAY_FONT_FAMILY)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(22.))
                                .text_color(rgb(TEXT))
                                .child("Sign in with Microsoft"),
                        )
                        .child(body)
                        .child(
                            div().flex().justify_end().child(
                                pill("cancel-sign-in", closing, false).on_click(
                                    cx.listener(|this, _, _, cx| this.cancel_sign_in(cx)),
                                ),
                            ),
                        ),
                ),
        )
    }
}

// Eternal: `LAUNCHER_SHOT_DIR=... cargo test launcher_shot`.
#[cfg(test)]
mod shot;

impl Render for Launcher {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let log = div()
            .absolute()
            .top(px(TITLE_BAR))
            .left_0()
            .right_0()
            .bottom_0()
            .px(px(40.))
            .pt(px(26.))
            .pb(px(26.))
            .flex()
            .flex_col()
            .child(self.log.clone());
        let content = div()
            .absolute()
            .top(px(TITLE_BAR))
            .left_0()
            .right_0()
            .bottom_0()
            .px(px(56.))
            .pt(px(40.))
            .pb(px(40.))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_start()
                    .child(self.logo())
                    .child(self.account_box(cx)),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_end()
                    .child(self.play_area(cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .text_size(px(13.))
                            .text_color(rgb(MUTED))
                            .child("Built on Pomme")
                            .child("GPL-3.0-or-later"),
                    ),
            );

        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .font_family(FONT_FAMILY)
            .text_color(rgb(TEXT))
            .bg(rgb(BACKGROUND))
            .child(
                div()
                    .absolute()
                    .top(px(TITLE_BAR))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .child(
                        img(self.background.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    ),
            )
            // Darkens the top, the left and the bottom, where the text sits.
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(alpha(BACKGROUND, 0xa0), 0.),
                linear_color_stop(alpha(BACKGROUND, 0x00), 0.28),
            )))
            .child(div().absolute().inset_0().bg(linear_gradient(
                90.,
                linear_color_stop(alpha(BACKGROUND, 0xd8), 0.),
                linear_color_stop(alpha(BACKGROUND, 0x00), 0.62),
            )))
            .child(div().absolute().inset_0().bg(linear_gradient(
                0.,
                linear_color_stop(alpha(BACKGROUND, 0xc0), 0.),
                linear_color_stop(alpha(BACKGROUND, 0x00), 0.45),
            )))
            .when(self.log_open, |root| {
                root.child(div().absolute().inset_0().bg(alpha(BACKGROUND, 0xb8)))
                    .child(log)
            })
            .when(!self.log_open, |root| root.child(content))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .child(self.title_bar()),
            )
            // An open menu (drawn over everything, at its control) closes on a
            // click anywhere else.
            .when(self.menu != Menu::None, |root| {
                root.child(
                    div()
                        .id("menu-backdrop")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.menu = Menu::None;
                            cx.notify();
                        })),
                )
            })
            .when_some(self.sign_in_dialog(cx), |root, dialog| root.child(dialog))
    }
}

fn crate_name() -> &'static str {
    "Eternal Client"
}

fn window_button(id: &'static str, icon: &'static str, close: bool) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(32.))
        .rounded(px(RADIUS))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |d| {
            d.bg(if close {
                alpha(DANGER, 0xd0)
            } else {
                hover_wash()
            })
        })
        // A press here isn't the start of a window drag.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(svg().path(icon).size(px(16.)).text_color(rgb(TEXT)))
}

fn dropdown(id: &'static str, label: &str, width: f32) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(width))
        .h(px(46.))
        .px_4()
        .flex()
        .items_center()
        .justify_between()
        .rounded(px(RADIUS))
        .bg(alpha(PANEL, 0xd8))
        .border_1()
        .border_color(border())
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(ACCENT)))
        .child(
            div()
                .text_size(px(18.))
                .text_color(rgb(TEXT))
                .child(label.to_string()),
        )
        .child(
            svg()
                .path("icons/chevron.svg")
                .size(px(16.))
                .text_color(rgb(TEXT)),
        )
}

fn menu_panel(width: f32) -> Div {
    div()
        .w(px(width))
        .max_h(px(380.))
        .p_1p5()
        .flex()
        .flex_col()
        .gap_0p5()
        .rounded(px(RADIUS))
        .bg(alpha(PANEL, 0xf8))
        .border_1()
        .border_color(border())
        .shadow_lg()
}

fn menu_item(id: impl Into<SharedString>, label: &str, selected: bool) -> Stateful<Div> {
    div()
        .id(gpui::ElementId::Name(id.into()))
        .px_3()
        .py_2()
        .rounded(px(RADIUS))
        .cursor_pointer()
        .text_size(px(16.))
        .text_color(rgb(TEXT))
        .when(selected, |d| d.bg(rgb(ACCENT)))
        .hover(|d| d.bg(hover_wash()))
        .child(label.to_string())
}

fn menu_item_with(id: &'static str, label: &str, value: &str) -> Stateful<Div> {
    menu_item(id, label, false)
        .flex()
        .justify_between()
        .gap_4()
        .child(div().text_color(rgb(ACCENT_HOVER)).child(value.to_string()))
}

fn menu_divider() -> Div {
    div().h(px(1.)).my_1().bg(rgb(SEPARATOR))
}

pub(crate) fn pill(id: &'static str, label: &str, primary: bool) -> Stateful<Div> {
    let (bg, hover) = if primary {
        (ACCENT, ACCENT_HOVER)
    } else {
        (BUTTON, BUTTON_HOVER)
    };
    div()
        .id(id)
        .px_4()
        .py_2()
        .rounded(px(RADIUS))
        .bg(rgb(bg))
        .cursor_pointer()
        .hover(move |d| d.bg(rgb(hover)))
        .text_size(px(15.))
        .text_color(rgb(TEXT))
        .child(label.to_string())
}

/// Opens a window on `launcher`: at start (`first`), and again when the
/// game exits.
fn open_window(launcher: Entity<Launcher>, first: bool, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
    let root = launcher.clone();
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            window_decorations: Some(WindowDecorations::Client),
            is_resizable: false,
            app_id: Some("eternal-client".into()),
            ..Default::default()
        },
        move |_, _| root,
    );
    cx.spawn(async move |cx| match window.await {
        Ok(handle) => {
            crate::fatal::WINDOW_OPENED.store(true, std::sync::atomic::Ordering::SeqCst);
            launcher.update(cx, |launcher, cx| {
                launcher.window = Some(handle.into());
                cx.notify();
            });
            let _ = handle.update(cx, |_, window, _| window.activate_window());
        }
        Err(e) => {
            let why = format!("{e:#}");
            eprintln!("Eternal Client: couldn't open the launcher window: {why}");
            // Eternal: at start, the game is still installed and started.
            if first {
                crate::fatal::without_window(&why);
            } else {
                crate::fatal::note(&format!("couldn't reopen the launcher window: {why}"));
            }
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    cx.activate(true);
}

pub fn run() {
    gpui_platform::application()
        .with_assets(assets::Icons)
        // The launcher lives on while its window is hidden for the game.
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            if let Err(e) = cx.text_system().add_fonts(vec![
                Cow::Borrowed(assets::OPEN_SANS_MEDIUM),
                Cow::Borrowed(assets::MONTSERRAT_SEMIBOLD),
                Cow::Borrowed(assets::JETBRAINS_MONO_REGULAR),
                Cow::Borrowed(assets::JETBRAINS_MONO_BOLD),
            ]) {
                eprintln!("Couldn't load the launcher's fonts: {e:#}");
                crate::fatal::note(&format!("couldn't load the launcher's fonts: {e:#}"));
            }
            if crate::fatal::window_skipped() {
                crate::fatal::without_window("ETERNAL_LAUNCHER_NO_WINDOW is set");
                cx.quit();
                return;
            }
            let launcher = cx.new(Launcher::new);
            let observer = launcher.clone();
            cx.on_window_closed(move |cx, id| {
                observer.update(cx, |launcher, cx| launcher.window_closed(id, cx));
            })
            .detach();
            open_window(launcher, true, cx);
        });
}
