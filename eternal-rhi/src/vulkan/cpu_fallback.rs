//! Eternal: drawing on the CPU as the last resort.
//!
//! A GPU driver can pass every check and still stop the game while the
//! renderer is being built: Dozen on a GPU shared into Windows Sandbox, or a
//! system driver that fails late (2026-12-17). If the game stops then, a
//! panic or (on Windows) a crash, it starts again at once with
//! `ETERNAL_VULKAN_DRIVER=cpu`: lavapipe only, Mesa's driver that draws on
//! the CPU. Slow, but it runs where nothing else does. The variable can also
//! be set by hand.

use std::sync::atomic::{AtomicBool, Ordering};

/// The variable that makes this run draw on the CPU.
pub const CPU_DRIVER_ENV: &str = "ETERNAL_VULKAN_DRIVER";

/// A GPU driver is in use and the renderer isn't built yet: stopping now
/// restarts the game on the CPU.
static STARTING_ON_GPU: AtomicBool = AtomicBool::new(false);

/// Eternal: the copy [`restart`] started, which this process waits for at
/// exit so a launcher or the test harness follows the game that runs.
static RESTARTED: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// Eternal: the renderer couldn't start and nothing took over.
static FAILED: AtomicBool = AtomicBool::new(false);

/// Eternal: records that the game stops because its renderer couldn't
/// start, so it exits with an error.
pub fn note_failure() {
    FAILED.store(true, Ordering::SeqCst);
}

/// Eternal: the exit code once the game's window has closed: the restarted
/// copy's, waited for, if there is one; 1 if the renderer couldn't start; 0
/// otherwise.
pub fn exit_code() -> i32 {
    let child = RESTARTED.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(mut child) = child {
        return child.wait().ok().and_then(|s| s.code()).unwrap_or(1);
    }
    i32::from(FAILED.load(Ordering::SeqCst))
}

/// Whether this run was asked to draw on the CPU.
pub fn forced() -> bool {
    std::env::var_os(CPU_DRIVER_ENV).is_some_and(|v| v == "cpu")
}

pub(super) fn starting_on_gpu(yes: bool) {
    STARTING_ON_GPU.store(yes && !forced(), Ordering::SeqCst);
}

/// Restarts the game on the CPU when it stops while starting on a GPU
/// driver. Call after the game's own panic hook is installed: that one
/// writes the log and crash report first.
pub fn install() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        restart();
    }));
    #[cfg(windows)]
    // SAFETY: the filter is a plain function with the expected signature.
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(on_crash));
    }
}

/// Starts this executable again with the same arguments, drawing on the CPU,
/// when a GPU driver is starting; once: the copy it starts never does this.
/// Whether it did.
pub fn restart() -> bool {
    if !STARTING_ON_GPU.swap(false, Ordering::SeqCst) {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    tracing::warn!("The game stopped while its GPU driver was starting; starting again on the CPU");
    match std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env(CPU_DRIVER_ENV, "cpu")
        .spawn()
    {
        Ok(child) => {
            *RESTARTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
            true
        }
        Err(_) => false,
    }
}

/// A crash, not a panic (a driver's own fault). The heap may already be
/// damaged, so this does as little as it can: start the CPU copy and end
/// this process without Windows' crash dialog.
#[cfg(windows)]
unsafe extern "system" fn on_crash(
    _info: *const windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    if restart() {
        // SAFETY: ends this process, which is already going down.
        unsafe {
            windows_sys::Win32::System::Threading::TerminateProcess(
                windows_sys::Win32::System::Threading::GetCurrentProcess(),
                1,
            );
        }
    }
    // EXCEPTION_CONTINUE_SEARCH: Windows' usual handling.
    0
}
