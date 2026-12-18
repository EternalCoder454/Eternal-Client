//! Eternal: the menus' file writes, off the main thread.
//!
//! Each options click saved `options.json` (and each server list change
//! `servers.json`) on the frame of the click: a file created, written and
//! renamed while the frame waited, a millisecond on a quick SSD and far more
//! on a slow disk or behind an antivirus. They're handed to one writer
//! thread instead, which writes each file as
//! [`eternal_core::util::write_atomic`] does. Writes to one file land in the
//! order they were asked for, and when several wait at once only the newest is
//! written. [`flush`] waits for them all, for the game's exit.

use std::path::PathBuf;
use std::sync::OnceLock;

use crossbeam_channel::{Receiver, Sender};

enum Job {
    Write {
        path: PathBuf,
        bytes: Vec<u8>,
        /// What the file is, for the log should the write fail.
        what: &'static str,
    },
    Flush(Sender<()>),
}

fn writer() -> &'static Sender<Job> {
    static WRITER: OnceLock<Sender<Job>> = OnceLock::new();
    WRITER.get_or_init(|| {
        let (tx, rx) = crossbeam_channel::unbounded();
        std::thread::Builder::new()
            .name("menu-writer".into())
            .spawn(move || run(&rx))
            .expect("failed to spawn the menu writer");
        tx
    })
}

/// Eternal: set for a game started with `--instance`, which shares another
/// game's folder: its settings changes last only as long as it runs, so the
/// main game's files are never overwritten.
static READ_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Eternal: from now on, settings writes are dropped ([`READ_ONLY`]).
pub fn set_read_only() {
    READ_ONLY.store(true, std::sync::atomic::Ordering::Relaxed);
    tracing::info!("Settings are read-only for this instance");
}

/// Eternal: whether settings files are left alone this run.
pub fn read_only() -> bool {
    READ_ONLY.load(std::sync::atomic::Ordering::Relaxed)
}

/// Writes `bytes` to `path` on the writer thread, replacing it whole.
pub fn write(path: PathBuf, bytes: Vec<u8>, what: &'static str) {
    if read_only() {
        return;
    }
    // Unit tests read the file straight back.
    if cfg!(any(test, feature = "test-util")) {
        write_now(&path, &bytes, what);
        return;
    }
    // The thread only ends with the process.
    let _ = writer().send(Job::Write { path, bytes, what });
}

/// Waits until every write asked for so far is on disk.
pub fn flush() {
    let (done, wait) = crossbeam_channel::bounded(1);
    if writer().send(Job::Flush(done)).is_ok() {
        let _ = wait.recv();
    }
}

fn write_now(path: &std::path::Path, bytes: &[u8], what: &'static str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(error) = eternal_core::util::write_atomic(path, bytes) {
        tracing::warn!("Failed to save {what} to {}: {error}", path.display());
        let mut failed = FAILED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !failed.contains(&what) {
            failed.push(what);
        }
    }
}

/// Eternal: what failed to save since the last [`take_failures`], so the
/// game can say so on screen (a full disk or a read-only folder used to
/// show only in the log).
static FAILED: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

/// The names of the files that failed to save since the last call.
pub fn take_failures() -> Vec<&'static str> {
    std::mem::take(
        &mut *FAILED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

fn run(rx: &Receiver<Job>) {
    for first in rx {
        let jobs: Vec<Job> = std::iter::once(first).chain(rx.try_iter()).collect();
        for (i, job) in jobs.iter().enumerate() {
            match job {
                Job::Write { path, bytes, what } => {
                    // A newer write to the same file waits behind it, and
                    // none waits for this one first.
                    let superseded = jobs[i + 1..]
                        .iter()
                        .take_while(|later| !matches!(later, Job::Flush(_)))
                        .any(|later| matches!(later, Job::Write { path: p, .. } if p == path));
                    if superseded {
                        continue;
                    }
                    write_now(path, bytes, what);
                }
                Job::Flush(done) => {
                    let _ = done.send(());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_write_lands_and_flush_waits_for_it() {
        let dir = std::env::temp_dir().join(format!("eternal-writer-{}", std::process::id()));
        let path = dir.join("nested").join("options.json");
        for i in 0..50 {
            write(path.clone(), format!("{i}").into_bytes(), "test");
        }
        flush();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "49");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_write_is_reported_once() {
        let dir = std::env::temp_dir().join(format!("eternal-writer-fail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A folder where the file should be: the rename can't replace it.
        let path = dir.join("taken");
        std::fs::create_dir_all(path.join("inside")).unwrap();
        write(path.clone(), b"a".to_vec(), "the test file");
        write(path, b"b".to_vec(), "the test file");
        let failed = take_failures();
        assert_eq!(failed.iter().filter(|w| **w == "the test file").count(), 1);
        assert!(!take_failures().contains(&"the test file"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
