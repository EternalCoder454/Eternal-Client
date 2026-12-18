//! Eternal: what the launcher does when it can't show its window.
//!
//! A launcher with no window used to print why to a console that closed with
//! it, so a player saw a black flash and nothing more (Windows Sandbox,
//! 2026-12-17). Now the reason goes to `launcher.log` and a dialog, and the
//! launcher still does its job without a window: it installs or updates the
//! game and starts it, since the game brings its own software Vulkan driver
//! for places where the launcher's Direct3D can't run.
//!
//! `ETERNAL_LAUNCHER_NO_WINDOW=1` takes this path on purpose. GPUI's own
//! messages (the GPU it picked, why it can't show windows) go to the same log,
//! at `info` or the level `RUST_LOG` names (`RUST_LOG=debug` for more).

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::game;
use crate::settings::Settings;
use crate::ui::runtime;

/// The launcher's own log: its errors and panics, not the game's.
pub fn log_path() -> PathBuf {
    game::root().join("launcher.log")
}

/// Adds a line to [`log_path`].
pub fn note(line: &str) {
    let path = log_path();
    let _ = std::fs::create_dir_all(game::root());
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _ = writeln!(file, "[{secs}] {line}");
    }
}

/// GPUI's `log` records, to [`log_path`].
struct FileLog(log::LevelFilter);

impl log::Log for FileLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= self.0
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            note(&format!(
                "{} {}: {}",
                record.level(),
                record.target(),
                record.args()
            ));
        }
    }

    fn flush(&self) {}
}

/// The level `RUST_LOG` names (its plain level, as in `RUST_LOG=debug`), or
/// `info`.
fn level() -> log::LevelFilter {
    std::env::var("RUST_LOG")
        .ok()
        .and_then(|v| {
            v.split(',')
                .find_map(|part| part.rsplit('=').next()?.trim().parse().ok())
        })
        .unwrap_or(log::LevelFilter::Info)
}

/// Starts [`log_path`] afresh for this run and sends GPUI's records to it.
pub fn start_log() {
    let _ = std::fs::create_dir_all(game::root());
    let _ = std::fs::write(log_path(), "");
    let level = level();
    if log::set_boxed_logger(Box::new(FileLog(level))).is_ok() {
        log::set_max_level(level);
    }
    note(&format!(
        "Eternal Client launcher {} on {} ({level})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS
    ));
}

/// Set once the launcher's window has opened: a panic after that is the
/// launcher's own bug, not a missing window, so it doesn't start the game.
pub static WINDOW_OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// After a panic: start the game without a window only if the window never
/// opened; otherwise say what happened.
pub fn after_panic() {
    let why = last_panic();
    if WINDOW_OPENED.load(std::sync::atomic::Ordering::SeqCst) {
        note(&format!(
            "the launcher stopped after its window opened: {why}"
        ));
        dialog(
            &format!(
                "The Eternal Client launcher stopped unexpectedly:\n{why}\n\n\
                 Details: {}",
                log_path().display()
            ),
            true,
        );
    } else {
        without_window(&why);
    }
}

/// The last panic's message, for [`without_window`] after it unwinds.
static LAST_PANIC: Mutex<Option<String>> = Mutex::new(None);

/// Logs every panic (with no console it would be lost) before the usual
/// report.
pub fn install_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".into());
        note(&format!("panic{place}: {message}"));
        *LAST_PANIC.lock().unwrap_or_else(|e| e.into_inner()) = Some(message);
        default(info);
    }));
}

pub fn last_panic() -> String {
    LAST_PANIC
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| "the launcher stopped unexpectedly".into())
}

/// Whether the player asked to skip the window.
pub fn window_skipped() -> bool {
    std::env::var_os("ETERNAL_LAUNCHER_NO_WINDOW").is_some_and(|v| v == "1")
}

/// Installs or updates the game and starts it, telling the player what's
/// happening in dialogs. `why` is the reason there's no window.
pub fn without_window(why: &str) {
    note(&format!("no launcher window: {why}"));
    // Asked, not done: a game that crashes at start would otherwise start
    // (and crash) every time the launcher is opened.
    let question = format!(
        "The launcher couldn't open its window here:\n{why}\n\n\
         Install or update Eternal Client and start it directly? The first \
         time this downloads a few hundred MB; the game opens when it's \
         ready.\n\nDetails: {}",
        log_path().display()
    );
    if !ask(&question) {
        note("the player chose not to start the game without the window");
        return;
    }

    match runtime().block_on(install_and_start()) {
        Ok(()) => note("started the game without the launcher window"),
        Err(e) => {
            note(&format!("couldn't start the game without a window: {e}"));
            dialog(
                &format!(
                    "Eternal Client couldn't start:\n{e}\n\nDetails: {}",
                    log_path().display()
                ),
                true,
            );
        }
    }
}

async fn install_and_start() -> Result<(), String> {
    // A failed release check still installs whatever is there already.
    let release = game::latest_release().await.unwrap_or_else(|e| {
        note(&format!("release check failed: {e}"));
        None
    });
    let state = game::state_with(release.as_ref());
    if !matches!(state, game::State::Ready(_)) {
        let progress = Arc::new(Mutex::new(pomme_install::Progress::default()));
        game::install(progress, release).await?;
    }
    let mut args = Vec::new();
    // The game restores the account from the credential store itself, and
    // asks the player to sign in again when it has expired.
    if let Some(uuid) = Settings::load().account {
        args.extend(["--account".into(), uuid]);
    }
    game::launch(&args)
        .map(|_| ())
        .map_err(|e| format!("Couldn't start the game: {e}"))
}

#[cfg(windows)]
fn dialog(text: &str, error: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MessageBoxW,
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("Eternal Client"));
    let icon = if error {
        MB_ICONERROR
    } else {
        MB_ICONINFORMATION
    };
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_SETFOREGROUND | icon,
        );
    }
}

#[cfg(not(windows))]
fn dialog(text: &str, _error: bool) {
    eprintln!("Eternal Client: {text}");
}

/// A Yes/No question; Yes is true.
#[cfg(windows)]
fn ask(text: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONWARNING, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("Eternal Client"));
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_SETFOREGROUND | MB_ICONWARNING,
        ) == IDYES
    }
}

/// Without a dialog to ask in, the player's choice is the environment
/// variable they set (or a window that failed): go ahead.
#[cfg(not(windows))]
fn ask(text: &str) -> bool {
    eprintln!("Eternal Client: {text}");
    true
}
