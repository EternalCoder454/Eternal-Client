//! What runs on the boot screen before the normal startup: updating a
//! release build to the newest one, then the first-run download of the
//! version's assets (`pomme_install`).

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use eternal_render::renderer::boot::BootScreen;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::app::core::AppCore;

#[derive(Clone)]
enum State {
    /// The window isn't up yet, so the job hasn't started.
    Waiting,
    Running(pomme_install::Progress),
    /// Eternal: with the likely cause, for the player to act on.
    Failed(&'static str),
    Done,
    /// The update is in; this binary hands over to it.
    Updated(PathBuf),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Update,
    Assets,
}

/// What the startup does after a frame of the boot screen.
pub enum Step {
    Running,
    /// Everything is in; the normal startup takes over the window.
    Done(Arc<Window>),
    /// A newer release replaced this one and started in its place.
    Relaunched,
}

pub struct Install {
    job: Job,
    needs_assets: bool,
    state: Arc<Mutex<State>>,
    window: Option<Arc<Window>>,
    screen: Option<BootScreen>,
    /// Eternal: when the job started; an update past [`SKIPPABLE_AFTER`]
    /// can be skipped with a click.
    started: Mutex<Option<std::time::Instant>>,
    /// Eternal: skipped; the job, still running, writes no more state.
    skipped: Arc<std::sync::atomic::AtomicBool>,
}

/// Eternal: an update this slow (a crawling or throttled connection) offers
/// to start the installed version instead.
const SKIPPABLE_AFTER: std::time::Duration = std::time::Duration::from_secs(15);

impl Install {
    /// The boot screen's work, or `None` when the normal startup can go
    /// straight ahead. The job starts once the window is up.
    pub fn new(core: &AppCore, update: bool) -> Option<Self> {
        let needs_assets = !core.data_dirs.is_installed(&core.version);
        let job = match (update, needs_assets) {
            (true, _) => Job::Update,
            (false, true) => Job::Assets,
            (false, false) => return None,
        };
        Some(Self {
            job,
            needs_assets,
            state: Arc::new(Mutex::new(State::Waiting)),
            window: None,
            screen: None,
            started: Mutex::new(None),
            skipped: Default::default(),
        })
    }

    fn start(&self, core: &AppCore) {
        *self
            .started
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(std::time::Instant::now());
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            State::Running(Default::default());
        let state = Arc::clone(&self.state);
        let skipped = Arc::clone(&self.skipped);
        let report = move |progress| {
            if !skipped.load(std::sync::atomic::Ordering::Acquire) {
                *state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = State::Running(progress)
            }
        };
        let job: Pin<Box<dyn Future<Output = State> + Send>> = match self.job {
            Job::Update => {
                let channel = core.menu.update_channel();
                Box::pin(async move {
                    match eternal_client_services::update::run(channel, &report).await {
                        Ok(Some(exe)) => State::Updated(exe),
                        Ok(None) => State::Done,
                        Err(reason) => {
                            tracing::warn!("Skipping the update: {reason}");
                            State::Done
                        }
                    }
                })
            }
            Job::Assets => {
                let dirs = core.data_dirs.clone();
                let version = core.version.clone();
                Box::pin(async move {
                    let result = pomme_install::install(
                        eternal_http::client(),
                        &dirs.assets_dir,
                        &dirs.versions_dir,
                        &version,
                        &report,
                    )
                    .await;
                    result.map_or_else(
                        |reason| {
                            tracing::warn!("Asset download failed: {reason}");
                            State::Failed(failure_hint(&reason.to_string()))
                        },
                        |()| State::Done,
                    )
                })
            }
        };
        let state = Arc::clone(&self.state);
        let skipped = Arc::clone(&self.skipped);
        let task = core.tokio_rt.spawn(async move {
            let next = job.await;
            if !skipped.load(std::sync::atomic::Ordering::Acquire) {
                *state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
            }
        });
        // A panic would otherwise leave the screen waiting forever.
        let state = Arc::clone(&self.state);
        core.tokio_rt.spawn(async move {
            if task.await.is_err() {
                *state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    State::Failed("something went wrong (see the log)");
            }
        });
    }

    /// Brings the window up, or back after Android took it, with its screen,
    /// and starts the job the first time. A download that failed while the
    /// app was away (Android freezes a backgrounded app, dropping its
    /// connections) picks up again.
    pub fn resume(&mut self, event_loop: &ActiveEventLoop, core: &AppCore) {
        self.retry(core);
        let window = match self.window.take() {
            Some(window) => window,
            None => match super::create_window(event_loop, core) {
                Ok(window) => window,
                Err(e) => {
                    super::report_window_failure(&e);
                    event_loop.exit();
                    return;
                }
            },
        };
        match BootScreen::new(
            &window,
            core.resources(),
            core.font_sources(),
            core.menu.vsync,
        ) {
            Ok(screen) => self.screen = Some(screen),
            Err(e) => {
                super::report_renderer_failure(&e);
                event_loop.exit();
            }
        }
        window.request_redraw();
        self.window = Some(window);
    }

    #[cfg(target_os = "ios")]
    pub fn window(&self) -> Option<&Window> {
        self.window.as_deref()
    }

    pub fn suspend(&mut self) {
        self.screen = None;
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if let Some(screen) = &mut self.screen
            && let Err(e) = screen.resize(width, height)
        {
            tracing::warn!("Download screen resize failed: {e}");
        }
    }

    /// Eternal: a slow update has run long enough to offer skipping it.
    fn skippable(&self) -> bool {
        self.job == Job::Update
            && self
                .started
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_some_and(|at| at.elapsed() >= SKIPPABLE_AFTER)
    }

    /// A click or tap retries a failed download (Eternal: or skips a slow
    /// update; the installed version starts, and the next start tries again).
    pub fn retry(&self, core: &AppCore) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(*state, State::Running(_)) && self.skippable() {
            tracing::info!("Update skipped by the player");
            self.skipped
                .store(true, std::sync::atomic::Ordering::Release);
            *state = State::Done;
            return;
        }
        drop(state);
        if matches!(
            *self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            State::Waiting | State::Failed(_)
        ) {
            self.start(core);
        }
    }

    pub fn frame(&mut self, core: &AppCore) -> Step {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let (progress, status) = match state {
            State::Waiting => (0.0, String::new()),
            State::Running(p) => (
                p.fraction(),
                match self.job {
                    Job::Update if self.skippable() => format!(
                        "Updating Eternal Client: {} (click to skip for now)",
                        p.status
                    ),
                    Job::Update => format!("Updating Eternal Client: {}", p.status),
                    Job::Assets => format!("Minecraft {}: {}", core.version, p.status),
                },
            ),
            State::Failed(hint) => (
                0.0,
                format!("Download failed: {hint}. Tap or click to retry."),
            ),
            State::Updated(exe) => match eternal_client_services::update::relaunch(&exe) {
                Ok(()) => return Step::Relaunched,
                Err(e) => {
                    // This build still runs fine from memory, so it carries
                    // on as if there were no update.
                    tracing::error!("Couldn't start the updated client: {e}");
                    *self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = State::Done;
                    (0.0, String::new())
                }
            },
            State::Done if self.job == Job::Update && self.needs_assets => {
                self.job = Job::Assets;
                self.start(core);
                (0.0, String::new())
            }
            State::Done => {
                // The full renderer makes its own surface on this window.
                self.screen = None;
                if let Some(window) = self.window.take() {
                    return Step::Done(window);
                }
                return Step::Running;
            }
        };
        if let Some(screen) = &mut self.screen
            && let Err(e) = screen.draw(progress, &status)
        {
            tracing::warn!("Download screen draw failed: {e}");
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
        Step::Running
    }
}

/// Eternal: the likely cause of a failed download, from its error text:
/// every failure said "check your connection", which sent players with a
/// wrong clock or a full disk looking in the wrong place.
fn failure_hint(reason: &str) -> &'static str {
    let r = reason.to_ascii_lowercase();
    if r.contains("certificate")
        && (r.contains("not valid") || r.contains("expired") || r.contains("notvalidyet"))
    {
        "your computer's date and time look wrong; set them correctly"
    } else if r.contains("no space") || r.contains("os error 28") || r.contains("os error 112") {
        "the disk is full; free some space"
    } else if r.contains("denied") || r.contains("os error 13") || r.contains("os error 5)") {
        "the game folder can't be written (an antivirus or permissions)"
    } else {
        "check your internet connection"
    }
}

#[cfg(test)]
mod hint_tests {
    use super::failure_hint;

    #[test]
    fn names_the_cause() {
        assert!(failure_hint("invalid peer certificate: Expired").contains("date"));
        assert!(failure_hint("write: No space left on device (os error 28)").contains("disk"));
        assert!(failure_hint("Access is denied. (os error 5)").contains("written"));
        assert!(failure_hint("dns error").contains("internet"));
    }
}
