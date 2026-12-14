//! A GPUI [`Platform`] whose run loop belongs to the game.
//!
//! The game calls [`crate::UiHost::frame`] once per frame: that drains the
//! main-thread task queue and asks each open window for a frame. Background
//! tasks run on a small worker pool and timers on one timer thread, like
//! GPUI's own Linux dispatcher, but nothing here owns an OS window, a display
//! connection or a GPU.

use std::cell::RefCell;
use std::collections::BinaryHeap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use anyhow::Result;
use gpui::{
    ActivityGuard, AnyWindowHandle, BackgroundExecutor, ClipboardItem, CursorStyle,
    DummyKeyboardMapper, ForegroundExecutor, Keymap, Menu, MenuItem, PathPromptOptions, Platform,
    PlatformDispatcher, PlatformDisplay, PlatformInfo, PlatformKeyboardLayout,
    PlatformKeyboardMapper, PlatformTextSystem, PlatformWindow, Priority, PriorityQueueReceiver,
    PriorityQueueSender, RunnableVariant, Task, ThermalState, WindowAppearance, WindowParams,
};
use parking_lot::{Condvar, Mutex};

use crate::window::{EmbedWindow, SharedWindow};

const WORKERS: usize = 2;

struct Timer {
    due: Instant,
    seq: u64,
    runnable: RunnableVariant,
}

impl PartialEq for Timer {
    fn eq(&self, other: &Self) -> bool {
        (self.due, self.seq) == (other.due, other.seq)
    }
}
impl Eq for Timer {}
impl PartialOrd for Timer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Timer {
    /// Reversed, so the heap pops the soonest timer first.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (other.due, other.seq).cmp(&(self.due, self.seq))
    }
}

#[derive(Default)]
struct Timers {
    heap: BinaryHeap<Timer>,
    seq: u64,
}

pub(crate) struct EmbedDispatcher {
    main_thread: ThreadId,
    main: PriorityQueueSender<RunnableVariant>,
    background: PriorityQueueSender<RunnableVariant>,
    timers: Arc<(Mutex<Timers>, Condvar)>,
}

impl EmbedDispatcher {
    /// The dispatcher, and the main-thread queue [`crate::UiHost`] drains.
    pub(crate) fn new() -> (Self, PriorityQueueReceiver<RunnableVariant>) {
        let (main, main_rx) = PriorityQueueReceiver::new();
        let (background, background_rx) = PriorityQueueReceiver::<RunnableVariant>::new();
        for i in 0..WORKERS {
            let rx = background_rx.clone();
            thread::Builder::new()
                .name(format!("ui-worker-{i}"))
                .spawn(move || {
                    for runnable in rx.iter() {
                        runnable.run();
                    }
                })
                .expect("spawning a UI worker thread");
        }
        let timers: Arc<(Mutex<Timers>, Condvar)> = Arc::default();
        let timer_state = timers.clone();
        thread::Builder::new()
            .name("ui-timer".into())
            .spawn(move || {
                let (lock, signal) = &*timer_state;
                let mut timers = lock.lock();
                loop {
                    let now = Instant::now();
                    match timers.heap.peek().map(|timer| timer.due) {
                        Some(due) if due <= now => {
                            let timer = timers.heap.pop().expect("peeked");
                            drop(timers);
                            timer.runnable.run();
                            timers = lock.lock();
                        }
                        Some(due) => {
                            signal.wait_for(&mut timers, due - now);
                        }
                        None => signal.wait(&mut timers),
                    }
                }
            })
            .expect("spawning the UI timer thread");
        (
            Self {
                main_thread: thread::current().id(),
                main,
                background,
                timers,
            },
            main_rx,
        )
    }
}

impl PlatformDispatcher for EmbedDispatcher {
    fn is_main_thread(&self) -> bool {
        thread::current().id() == self.main_thread
    }

    fn dispatch(&self, runnable: RunnableVariant, priority: Priority) {
        if let Err(error) = self.background.send(priority, runnable) {
            std::mem::forget(error);
        }
    }

    fn dispatch_on_main_thread(&self, runnable: RunnableVariant, priority: Priority) {
        // A failed send means the host is gone; the runnable may wrap a
        // future that is not `Send`, so it must not drop off the main thread.
        if let Err(error) = self.main.send(priority, runnable) {
            std::mem::forget(error);
        }
    }

    fn dispatch_after(&self, duration: Duration, runnable: RunnableVariant) {
        let (lock, signal) = &*self.timers;
        let mut timers = lock.lock();
        timers.seq += 1;
        let seq = timers.seq;
        timers.heap.push(Timer {
            due: Instant::now() + duration,
            seq,
            runnable,
        });
        signal.notify_one();
    }

    fn spawn_realtime(&self, f: Box<dyn FnOnce() + Send>) {
        thread::spawn(f);
    }
}

struct KeyboardLayout;

impl PlatformKeyboardLayout for KeyboardLayout {
    fn id(&self) -> &str {
        "eternal.game"
    }

    fn name(&self) -> &str {
        "Game"
    }
}

pub(crate) struct EmbedPlatform {
    background: BackgroundExecutor,
    foreground: ForegroundExecutor,
    text_system: Arc<dyn PlatformTextSystem>,
    /// Every window GPUI opened, for the host to drive.
    pub(crate) windows: RefCell<Vec<SharedWindow>>,
    clipboard: Mutex<Option<ClipboardItem>>,
    pub(crate) cursor: Mutex<CursorStyle>,
    open_url: Box<dyn Fn(&str)>,
}

impl EmbedPlatform {
    pub(crate) fn new(
        dispatcher: Arc<EmbedDispatcher>,
        text_system: Arc<dyn PlatformTextSystem>,
        open_url: Box<dyn Fn(&str)>,
    ) -> Self {
        Self {
            background: BackgroundExecutor::new(dispatcher.clone()),
            foreground: ForegroundExecutor::new(dispatcher),
            text_system,
            windows: RefCell::default(),
            clipboard: Mutex::default(),
            cursor: Mutex::new(CursorStyle::Arrow),
            open_url,
        }
    }
}

impl Platform for EmbedPlatform {
    fn platform_info(&self) -> PlatformInfo {
        PlatformInfo {
            os: if cfg!(target_os = "macos") {
                gpui::OperatingSystem::Mac
            } else if cfg!(target_os = "windows") {
                gpui::OperatingSystem::Windows
            } else {
                gpui::OperatingSystem::Linux
            },
            target: gpui::PlatformTarget::Native,
        }
    }

    fn background_executor(&self) -> BackgroundExecutor {
        self.background.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.foreground.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.text_system.clone()
    }

    /// The game owns the run loop: launch and hand control straight back
    /// (`Application::run_embedded`).
    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        on_finish_launching();
    }

    fn quit(&self) {}

    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<std::ffi::OsString>) {}

    fn activate(&self, _ignoring_other_apps: bool) {}

    fn hide(&self) {}

    fn hide_other_apps(&self) {}

    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        Vec::new()
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        None
    }

    fn on_displays_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn active_window(&self) -> Option<AnyWindowHandle> {
        self.windows.borrow().last().map(|window| window.handle())
    }

    fn open_window(
        &self,
        handle: AnyWindowHandle,
        options: WindowParams,
    ) -> Result<Box<dyn PlatformWindow>> {
        let window = EmbedWindow::new(handle, options);
        self.windows.borrow_mut().push(window.shared());
        Ok(Box::new(window))
    }

    fn window_appearance(&self) -> WindowAppearance {
        WindowAppearance::Dark
    }

    fn open_url(&self, url: &str) {
        (self.open_url)(url);
    }

    fn on_open_urls(&self, _callback: Box<dyn FnMut(Vec<String>)>) {}

    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }

    fn prompt_for_paths(
        &self,
        _options: PathPromptOptions,
    ) -> futures_oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        futures_oneshot::channel().1
    }

    fn prompt_for_new_path(
        &self,
        _directory: &Path,
        _suggested_name: Option<&str>,
    ) -> futures_oneshot::Receiver<Result<Option<PathBuf>>> {
        futures_oneshot::channel().1
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }

    fn reveal_path(&self, _path: &Path) {}

    fn open_with_system(&self, _path: &Path) {}

    fn on_quit(&self, _callback: Box<dyn FnMut() -> bool>) {}

    fn on_reopen(&self, _callback: Box<dyn FnMut()>) {}

    fn on_system_sleep(&self, _callback: Box<dyn FnMut()>) {}

    fn on_system_wake(&self, _callback: Box<dyn FnMut()>) {}

    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {}

    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}

    fn on_app_menu_action(&self, _callback: Box<dyn FnMut(&dyn gpui::Action)>) {}

    fn on_will_open_app_menu(&self, _callback: Box<dyn FnMut()>) {}

    fn on_validate_app_menu_command(&self, _callback: Box<dyn FnMut(&dyn gpui::Action) -> bool>) {}

    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }

    fn on_thermal_state_change(&self, _callback: Box<dyn FnMut()>) {}

    fn prevent_idle_sleep(&self, _reason: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Ok(ActivityGuard::noop()))
    }

    fn app_path(&self) -> Result<PathBuf> {
        Ok(std::env::current_exe()?)
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        anyhow::bail!("no auxiliary executable {name}")
    }

    fn set_cursor_style(&self, style: CursorStyle) {
        *self.cursor.lock() = style;
    }

    fn hide_cursor_until_mouse_moves(&self) {}

    fn is_cursor_visible(&self) -> bool {
        true
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        self.clipboard.lock().clone()
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        *self.clipboard.lock() = Some(item);
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn read_from_primary(&self) -> Option<ClipboardItem> {
        None
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn write_to_primary(&self, _item: ClipboardItem) {}

    #[cfg(target_os = "macos")]
    fn read_from_find_pasteboard(&self) -> Option<ClipboardItem> {
        None
    }

    #[cfg(target_os = "macos")]
    fn write_to_find_pasteboard(&self, _item: ClipboardItem) {}

    fn write_credentials(&self, _url: &str, _username: &str, _password: &[u8]) -> Task<Result<()>> {
        Task::ready(Err(anyhow::anyhow!("the game UI keeps no credentials")))
    }

    fn read_credentials(&self, _url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Ok(None))
    }

    fn delete_credentials(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(KeyboardLayout)
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }

    fn on_keyboard_layout_change(&self, _callback: Box<dyn FnMut()>) {}
}

/// `futures::channel::oneshot`, which GPUI's prompt signatures name.
mod futures_oneshot {
    pub(crate) use futures::channel::oneshot::{Receiver, channel};
}
