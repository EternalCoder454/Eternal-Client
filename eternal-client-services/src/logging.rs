use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::prelude::*;
use tracing_subscriber::{EnvFilter, fmt};

/// Starts logging once per process, which Android can run `android_main` in
/// twice. The guard flushes the log file when dropped; Android keeps it for
/// the process instead, so a later run still writes to that file.
pub fn init(log_dir: &Path, instance: Option<&str>) -> Option<WorkerGuard> {
    if tracing::dispatcher::has_been_set() {
        return None;
    }
    // Eternal: the first game in a folder owns `latest.log` and rotates it;
    // a second one (or a named `--instance`) logs to a file of its own
    // instead of rotating away a log still being written.
    let file = match instance {
        Some(name) => format!("latest-{name}.log"),
        None if claim_primary(log_dir) => {
            if let Err(e) = rotate(log_dir) {
                eprintln!("Failed to compress the last log ({e}); kept as previous.log.");
            }
            LATEST_LOG.to_owned()
        }
        None => format!("latest-{}.log", std::process::id()),
    };
    // Eternal: a log file that can't be made (a read-only or unplugged
    // folder) leaves the console log alone; `rolling::never` panicked.
    let file_appender = match CappedLog::open(&log_dir.join(&file)) {
        Ok(appender) => appender,
        Err(e) => {
            eprintln!(
                "Can't write the log in {} ({e}); logging to the console only.",
                log_dir.display()
            );
            let stdout_filter =
                EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
            tracing_subscriber::registry()
                .with(console_layer().with_filter(stdout_filter))
                .init();
            return None;
        }
    };
    let _ = LOG_FILE.set(log_dir.join(&file));
    // The default queues 128k lines up front (~4 MB); a file write keeps up
    // with far fewer, and a full queue drops lines rather than blocking.
    let (non_blocking, guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
        .buffered_lines_limit(16_384)
        .finish(file_appender);

    // Eternal: the file logs this client's debug lines and everyone else's
    // info (hyper, reqwest and symphonia chatter at debug filled it); both
    // outputs follow `RUST_LOG` when it is set.
    let file_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILE_FILTER));
    let stdout_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    tracing_subscriber::registry()
        .with(
            fmt::layer()
                .with_ansi(false)
                .with_writer(non_blocking)
                .with_filter(file_filter),
        )
        .with(console_layer().with_filter(stdout_filter))
        .init();

    if cfg!(target_os = "android") {
        std::mem::forget(guard);
        return None;
    }
    Some(guard)
}

const LATEST_LOG: &str = "latest.log";

/// Eternal: the lock on `latest.log.lock`, held for the process's life.
static PRIMARY: OnceLock<std::fs::File> = OnceLock::new();
/// Eternal: set once this game is known to be the folder's first.
static IS_PRIMARY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Eternal: whether this is the only game running from this folder, taking
/// a lock file's exclusive lock to find out. The lock goes with the process,
/// so a crashed game never leaves it stuck.
fn claim_primary(log_dir: &Path) -> bool {
    let primary = try_claim_primary(log_dir);
    IS_PRIMARY.store(primary, std::sync::atomic::Ordering::Relaxed);
    primary
}

fn try_claim_primary(log_dir: &Path) -> bool {
    if PRIMARY.get().is_some() {
        return true;
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(log_dir.join("latest.log.lock"))
    else {
        // No lock to be had: behave as one game always did.
        return true;
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = PRIMARY.set(file);
            true
        }
        Err(_) => false,
    }
}

/// Eternal: whether this game is the first one running from its folder (it
/// holds `latest.log`); Discord and the like stay with that one.
pub fn is_primary_instance() -> bool {
    IS_PRIMARY.load(std::sync::atomic::Ordering::Relaxed)
}
/// The log file's filter when `RUST_LOG` is unset.
const DEFAULT_FILE_FILTER: &str = "info,pomme_client=debug";
/// The log file, for the panic hook.
static LOG_FILE: OnceLock<PathBuf> = OnceLock::new();

/// Panics to the log, written on the spot: the abort that follows one
/// (`app::state_slot`) never lets the log's writer thread get to it, and a
/// release build has no console for the default hook's message. Android
/// drops stderr, so one before logging starts goes straight to logcat.
pub fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log_panic(info);
        // Eternal: a crash report, offered on the next launch.
        crate::crash_report::write(info);
        default_hook(info);
    }));
}

fn log_panic(info: &std::panic::PanicHookInfo) {
    let path = LOG_FILE.get();
    if let Some(path) = path {
        let line = format!("{} PANIC {info}\n", chrono::Utc::now().to_rfc3339());
        let _ = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .and_then(|mut file| std::io::Write::write_all(&mut file, line.as_bytes()));
    }
    // The default hook prints it to stderr, which Android drops, so logcat
    // gets it alone: the global dispatch would write the file a second time.
    #[cfg(target_os = "android")]
    {
        let logcat = tracing_subscriber::registry().with(console_layer());
        tracing::subscriber::with_default(logcat, || tracing::error!("{info}"));
    }
    #[cfg(not(target_os = "android"))]
    if path.is_none() && tracing::dispatcher::has_been_set() {
        tracing::error!("{info}");
    }
}

/// Stdout, or logcat on Android, which drops stdout.
fn console_layer<S>() -> impl tracing_subscriber::Layer<S>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    #[cfg(target_os = "android")]
    return paranoid_android::layer("pomme").with_ansi(false);
    #[cfg(not(target_os = "android"))]
    fmt::layer().with_writer(std::io::stdout)
}

const MAX_LOG_FILES: usize = 5;

/// Eternal: the most one session's log holds. Days in a busy lobby log every
/// chat line; the file grew to gigabytes and the next start read it whole.
const MAX_LOG_BYTES: u64 = 256 * 1024 * 1024;

/// Eternal: the log file, emptied and started again (with a note) when it
/// passes [`MAX_LOG_BYTES`]: the newest lines are the ones a report needs.
/// Opened for appending, so a write after the trim lands at the start.
struct CappedLog {
    file: std::fs::File,
    written: u64,
}

impl CappedLog {
    fn open(path: &Path) -> std::io::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        let written = file.metadata().map_or(0, |m| m.len());
        Ok(Self { file, written })
    }
}

impl std::io::Write for CappedLog {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.written + buf.len() as u64 > MAX_LOG_BYTES {
            self.file.set_len(0)?;
            let note = b"--- The log passed 256 MB; earlier lines were dropped ---\n";
            self.file.write_all(note)?;
            self.written = note.len() as u64;
        }
        let n = self.file.write(buf)?;
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Eternal: the last `max` bytes of `path`, from the first whole line,
/// without reading the rest (a crash report wants only the end).
pub(crate) fn read_tail(path: &Path, max: u64) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(max);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity((len - start) as usize);
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(match (start, text.find('\n')) {
        (0, _) | (_, None) => text.into_owned(),
        (_, Some(i)) => text[i + 1..].to_owned(),
    })
}

/// Eternal: the log file this game writes, for the crash report.
pub(crate) fn log_file() -> Option<&'static Path> {
    LOG_FILE.get().map(PathBuf::as_path)
}

fn rotate(log_dir: &Path) -> std::io::Result<()> {
    let latest = log_dir.join(LATEST_LOG);
    if !latest.exists() {
        return Ok(());
    }
    let modified = latest.metadata()?.modified()?;

    // Checked: `From<SystemTime>` panics past year 9999, and a log file
    // can carry any time stamp; one out of range is named for today.
    let datetime = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_secs()).ok())
        .and_then(|secs| time::OffsetDateTime::from_unix_timestamp(secs).ok())
        .unwrap_or_else(time::OffsetDateTime::now_utc);
    let date = datetime
        .format(time::macros::format_description!("[year]-[month]-[day]"))
        .map_err(std::io::Error::other)?;

    let index = (1..)
        .find(|i| !log_dir.join(format!("{date}-{i}.log.gz")).exists())
        .unwrap();
    let dest = log_dir.join(format!("{date}-{index}.log.gz"));

    let compress = || -> std::io::Result<()> {
        // Eternal: streamed, not read into memory whole.
        let mut input = std::fs::File::open(&latest)?;
        let output_file = std::fs::File::create(&dest)?;
        let mut encoder =
            flate2::write::GzEncoder::new(output_file, flate2::Compression::default());
        std::io::copy(&mut input, &mut encoder)?;
        encoder.finish().map_err(std::io::Error::other)?.sync_all()
    };
    if let Err(e) = compress() {
        // Eternal: a full disk left half an archive; the last session's log
        // (the one that explains a crash) is kept whole under another name
        // instead, a rename needing no space.
        let _ = std::fs::remove_file(&dest);
        std::fs::rename(&latest, log_dir.join("previous.log"))?;
        return Err(e);
    }
    std::fs::remove_file(&latest)?;

    cleanup_old_logs(log_dir);

    Ok(())
}

fn cleanup_old_logs(log_dir: &Path) {
    // Eternal: a second game's `latest-<pid>.log` was never removed; one
    // untouched for a week is from a game long gone.
    let week = std::time::Duration::from_secs(7 * 24 * 3600);
    for entry in std::fs::read_dir(log_dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let pid_log = name
            .strip_prefix("latest-")
            .and_then(|rest| rest.strip_suffix(".log"))
            .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()));
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > week);
        if pid_log && old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let mut gz_files: Vec<_> = std::fs::read_dir(log_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "gz"))
        .collect();

    if gz_files.len() <= MAX_LOG_FILES {
        return;
    }

    gz_files.sort_by_key(|e| {
        e.metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
    });

    for entry in &gz_files[..gz_files.len() - MAX_LOG_FILES] {
        let _ = std::fs::remove_file(entry.path());
    }
}

#[cfg(test)]
mod cap_tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn the_log_starts_again_past_its_cap_and_the_tail_reads_whole_lines() {
        let dir = std::env::temp_dir().join(format!("eternal-log-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("latest.log");
        let mut log = CappedLog::open(&path).unwrap();
        log.written = MAX_LOG_BYTES - 4;
        log.write_all(b"first line\n").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("--- The log passed"));
        assert!(text.ends_with("first line\n"));
        std::fs::write(&path, "aaaa\nbbbb\ncccc\n").unwrap();
        assert_eq!(read_tail(&path, 8).unwrap(), "cccc\n");
        assert_eq!(read_tail(&path, 100).unwrap(), "aaaa\nbbbb\ncccc\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_lands_in_the_log() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "pomme-panic-hook-test-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join(LATEST_LOG);
        LOG_FILE.set(log.clone()).unwrap();

        // Process-wide while it runs; the previous hook comes back after.
        let previous = std::sync::Arc::new(std::panic::take_hook());
        let chained = std::sync::Arc::clone(&previous);
        std::panic::set_hook(Box::new(move |info| {
            log_panic(info);
            chained(info);
        }));
        let _ = std::panic::catch_unwind(|| panic!("the message under test"));
        drop(std::panic::take_hook());
        if let Ok(previous) = std::sync::Arc::try_unwrap(previous) {
            std::panic::set_hook(previous);
        }

        let written = std::fs::read_to_string(&log).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(written.contains("PANIC") && written.contains("the message under test"));
    }

    #[test]
    fn the_default_file_filter_parses_and_keeps_our_debug_lines() {
        let filter = EnvFilter::new(DEFAULT_FILE_FILTER);
        assert_eq!(
            filter.max_level_hint(),
            Some(tracing::level_filters::LevelFilter::DEBUG)
        );
    }
}
