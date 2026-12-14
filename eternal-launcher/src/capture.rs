//! The running game's output, read through pipes: each line goes to
//! `latest.log` (colour codes stripped) and to the launcher, which shows it
//! in the log view.
//!
//! The pipes are read for as long as the game writes to them, whether or
//! not anything shows the lines, so the game never blocks on a full pipe.
//! While the game runs the launcher stays alive to read them (hidden, if its
//! window was closed): with nobody reading, the game's next log line would
//! fail to write.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::log_line::strip_ansi;

/// How the game ended.
#[derive(Clone, Debug)]
pub struct Exit {
    pub success: bool,
    /// `exit status: 0`, `signal: 11 (SIGSEGV) (core dumped)` and the like.
    pub description: String,
}

enum Event {
    Line(String),
    Exited(Exit),
}

/// The game's output so far, taken a batch at a time.
pub struct Capture {
    events: Receiver<Event>,
}

/// What arrived since the last [`Capture::drain`].
#[derive(Default)]
pub struct Batch {
    pub lines: Vec<String>,
    /// Set once the game has exited and its output has been read.
    pub exit: Option<Exit>,
}

impl Capture {
    pub fn drain(&self) -> Batch {
        let mut batch = Batch::default();
        loop {
            match self.events.try_recv() {
                Ok(Event::Line(line)) => batch.lines.push(line),
                Ok(Event::Exited(exit)) => {
                    batch.exit = Some(exit);
                    break;
                }
                Err(TryRecvError::Empty) => break,
                // Every thread ended without an exit: it couldn't be waited on.
                Err(TryRecvError::Disconnected) => {
                    batch.exit = Some(Exit {
                        success: false,
                        description: "unknown".into(),
                    });
                    break;
                }
            }
        }
        batch
    }
}

/// Starts `command` with its stdout and stderr piped, writing what it prints
/// to `log` as well.
pub fn spawn(mut command: Command, log: &Path) -> std::io::Result<Capture> {
    let file = Arc::new(Mutex::new(File::create(log)?));
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let (tx, rx) = mpsc::channel();
    let finished = Arc::new(AtomicUsize::new(0));
    let mut readers = 0;
    if let Some(out) = child.stdout.take() {
        readers += 1;
        pump(
            "game-stdout",
            out,
            tx.clone(),
            file.clone(),
            finished.clone(),
        )?;
    }
    if let Some(err) = child.stderr.take() {
        readers += 1;
        pump("game-stderr", err, tx.clone(), file, finished.clone())?;
    }
    std::thread::Builder::new()
        .name("game-wait".into())
        .spawn(move || {
            let exit = match child.wait() {
                Ok(status) => Exit {
                    success: status.success(),
                    description: status.to_string(),
                },
                Err(e) => Exit {
                    success: false,
                    description: format!("couldn't wait for it: {e}"),
                },
            };
            // Let the readers get to the end of the output first. Something
            // the game started can hold the pipes open past its exit, so
            // don't wait for them forever.
            let deadline = Instant::now() + Duration::from_secs(2);
            while finished.load(Ordering::Acquire) < readers && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = tx.send(Event::Exited(exit));
        })?;
    Ok(Capture { events: rx })
}

/// Reads `stream` a line at a time on a thread of its own.
fn pump(
    name: &str,
    stream: impl Read + Send + 'static,
    tx: Sender<Event>,
    file: Arc<Mutex<File>>,
    finished: Arc<AtomicUsize>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
                while matches!(buf.last(), Some(b'\n' | b'\r')) {
                    buf.pop();
                }
                let line = strip_ansi(&String::from_utf8_lossy(&buf));
                if let Ok(mut file) = file.lock() {
                    let _ = writeln!(file, "{line}");
                }
                // Nothing listening any more: keep reading, for the file.
                let _ = tx.send(Event::Line(line));
            }
            finished.fetch_add(1, Ordering::Release);
        })
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_both_streams_to_the_view_and_the_file() {
        let dir = std::env::temp_dir().join(format!("eternal-capture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("latest.log");
        let mut command = Command::new("sh");
        command.args([
            "-c",
            "printf '\\033[32m INFO\\033[0m out\\r\\n'; printf 'err\\n' >&2; printf 'tail'; exit 3",
        ]);
        let capture = spawn(command, &log).unwrap();
        let mut lines = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        let exit = loop {
            let batch = capture.drain();
            lines.extend(batch.lines);
            if let Some(exit) = batch.exit {
                break exit;
            }
            assert!(Instant::now() < deadline, "the command never finished");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(!exit.success);
        assert!(exit.description.contains('3'), "{}", exit.description);
        lines.sort();
        assert_eq!(lines, [" INFO out", "err", "tail"]);
        let mut written: Vec<String> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(String::from)
            .collect();
        written.sort();
        assert_eq!(written, lines);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
