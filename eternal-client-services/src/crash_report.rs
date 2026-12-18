//! Eternal: crash reports. A panic writes `crash-reports/crash-<time>.txt`
//! in the game directory: what panicked and where, a backtrace, the build
//! and system, and the end of the log. The next launch opens on a screen
//! saying so, with the report a click from the clipboard
//! (`ui/menu/crashed.rs`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static GAME_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The last lines of the log a report carries.
const LOG_TAIL_LINES: usize = 150;
/// Marks a report the player hasn't seen, naming it.
const UNSEEN: &str = ".unseen";

fn reports_dir(game_dir: &Path) -> PathBuf {
    game_dir.join("crash-reports")
}

/// Where reports go; set once the game directory is known.
pub fn set_dir(game_dir: PathBuf) {
    let _ = GAME_DIR.set(game_dir);
}

/// Writes a report for a panic, from the panic hook. Nothing here may
/// panic, so every failure is dropped.
pub fn write(info: &std::panic::PanicHookInfo) {
    let Some(game_dir) = GAME_DIR.get() else {
        return;
    };
    let dir = reports_dir(game_dir);
    let _ = std::fs::create_dir_all(&dir);
    let now = chrono::Local::now();
    let name = format!("crash-{}-client.txt", now.format("%Y-%m-%d_%H.%M.%S"));
    let backtrace = std::backtrace::Backtrace::force_capture();
    // Eternal: this game's own log (a second game writes `latest-<pid>`),
    // and only its end: a days-long log read whole inside the panic hook
    // could run out of memory there.
    let log_path = crate::logging::log_file()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| game_dir.join("logs").join("latest.log"));
    let log_tail = crate::logging::read_tail(&log_path, 512 * 1024)
        .map(|log| {
            let lines: Vec<&str> = log.lines().collect();
            lines[lines.len().saturating_sub(LOG_TAIL_LINES)..].join("\n")
        })
        .unwrap_or_else(|e| format!("(no log: {e})"));
    let report = format!(
        "---- Eternal Client Crash Report ----\n\
         Time: {}\n\
         Version: {} ({})\n\
         OS: {} {}\n\
         Thread: {}\n\n\
         {info}\n\n\
         -- Backtrace --\n{backtrace}\n\n\
         -- Last {LOG_TAIL_LINES} log lines --\n{log_tail}\n",
        now.to_rfc3339(),
        env!("CARGO_PKG_VERSION"),
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::current().name().unwrap_or("unnamed"),
    );
    if let Ok(mut file) = std::fs::File::create(dir.join(&name)) {
        let _ = file.write_all(report.as_bytes());
        // Only the main thread's panic ends the game; a worker's is kept
        // but not raised at the next launch.
        if std::thread::current().name() == Some("main") {
            let _ = std::fs::write(dir.join(UNSEEN), &name);
        }
    }
}

/// A report the player hasn't seen yet: its path and its panic line. Marks
/// it seen.
pub fn take_unseen(game_dir: &Path) -> Option<(PathBuf, String)> {
    let dir = reports_dir(game_dir);
    let name = std::fs::read_to_string(dir.join(UNSEEN)).ok()?;
    let _ = std::fs::remove_file(dir.join(UNSEEN));
    let path = dir.join(name.trim());
    let report = std::fs::read_to_string(&path).ok()?;
    let summary = report
        .lines()
        .skip_while(|line| !line.is_empty())
        .find(|line| !line.trim().is_empty())
        .unwrap_or("The game stopped unexpectedly.")
        .to_owned();
    Some((path, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unseen_report_is_offered_once() {
        let dir = std::env::temp_dir().join(format!("eternal-crash-{}", std::process::id()));
        let reports = reports_dir(&dir);
        std::fs::create_dir_all(&reports).unwrap();
        std::fs::write(
            reports.join("crash-x.txt"),
            "---- Eternal Client Crash Report ----\nTime: t\n\npanicked at src/a.rs:1:1:\nboom\n",
        )
        .unwrap();
        std::fs::write(reports.join(UNSEEN), "crash-x.txt").unwrap();
        let (path, summary) = take_unseen(&dir).expect("offered");
        assert_eq!(path, reports.join("crash-x.txt"));
        assert_eq!(summary, "panicked at src/a.rs:1:1:");
        assert!(take_unseen(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
