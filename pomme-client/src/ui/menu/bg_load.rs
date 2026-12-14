// Eternal: a result computed on a worker thread and polled each frame, so a
// menu that reads the disk or the OS credential store never blocks a frame.
// GPL-3.0-or-later.

use std::sync::mpsc::{Receiver, channel};

/// One background computation. Dropping it abandons the result.
pub(super) struct BgLoad<T> {
    rx: Receiver<T>,
}

impl<T: Send + 'static> BgLoad<T> {
    pub(super) fn spawn(work: impl FnOnce() -> T + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new()
            .name("menu-load".into())
            .spawn(move || {
                // The receiver may be gone by now; that only means nobody
                // waits.
                let _ = tx.send(work());
            });
        if let Err(e) = spawned {
            tracing::warn!("Could not start a menu loader thread: {e}");
        }
        Self { rx }
    }

    /// The result once it's ready, `None` while it runs.
    pub(super) fn poll(&self) -> Option<T> {
        self.rx.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivers_the_result_once() {
        let load = BgLoad::spawn(|| 7);
        let mut got = None;
        for _ in 0..1000 {
            if let Some(v) = load.poll() {
                got = Some(v);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(got, Some(7));
        assert!(load.poll().is_none());
    }
}
