//! The debug test harness (`--features test-harness`, tests/ingame/README.md):
//! scripts and a localhost socket that drive the client through the same
//! paths as its UI, for in-game integration tests.

pub(crate) use crate::ui::harness_buttons as buttons; // Eternal: in the UI (2026-12-15 crate split)
mod agent;
pub(crate) mod exec;
mod protocol;
mod script;
mod socket;

use std::path::PathBuf;
use std::time::Instant;

use crossbeam_channel::Receiver;
use exec::Outcome;
use script::Script;
use serde_json::json;
use socket::{Reply, Request};

use crate::app::core::AppCore;
use crate::app::phases::AppPhase;

pub struct Harness {
    socket: Option<Receiver<Request>>,
    script: Option<Script>,
    /// Socket screenshots waiting to be written, and when each was asked for.
    pending_shots: Vec<(PathBuf, Option<u32>, Instant, Reply)>,
    exit_code: Option<i32>,
    /// Eternal: what agents' event streams compare frames by.
    watch: agent::Watch,
    _discovery: Option<agent::Discovery>,
}

impl Harness {
    /// The harness the launch args ask for, if any.
    pub fn from_args(
        port: Option<u16>,
        script: Option<PathBuf>,
        out_dir: Option<PathBuf>,
    ) -> Result<Option<Self>, String> {
        if port.is_none() && script.is_none() {
            return Ok(None);
        }
        let socket = port
            .map(socket::serve)
            .transpose()
            .map_err(|e| format!("test harness socket: {e}"))?;
        // Eternal: a port of 0 takes any free one and names it in a
        // discovery file, so several clients run side by side.
        let discovery = socket
            .as_ref()
            .and_then(|(_, bound)| (port == Some(0)).then(|| agent::Discovery::write(*bound)))
            .flatten();
        let socket = socket.map(|(requests, _)| requests);
        let script = script
            .map(|path| Script::load(&path, out_dir))
            .transpose()?;
        Ok(Some(Self {
            socket,
            script,
            pending_shots: Vec::new(),
            exit_code: None,
            watch: agent::Watch::default(),
            _discovery: discovery,
        }))
    }

    /// Runs once per frame, after the phase update.
    pub fn tick(&mut self, core: &mut AppCore, phase: &mut AppPhase) {
        buttons::end_frame();
        if let Some(socket) = &self.socket {
            for (command, reply) in socket.try_iter() {
                match exec::run(&command, core, phase) {
                    Outcome::Done(result) => {
                        let _ = reply.send(result);
                    }
                    Outcome::Screenshot(path, max_width) => {
                        self.pending_shots
                            .push((path, max_width, Instant::now(), reply));
                    }
                }
            }
        }
        self.pending_shots
            .retain(|(path, max_width, asked, reply)| {
                let Some(result) = exec::screenshot_progress(phase, path, *asked) else {
                    return true;
                };
                let result = result.and_then(|()| match max_width {
                    Some(width) => shrink_screenshot(path, *width),
                    None => Ok(()),
                });
                let _ = reply.send(result.map(|()| json!(path)));
                false
            });
        self.watch.observe(core, phase);
        if self.exit_code.is_none()
            && let Some(script) = &mut self.script
        {
            self.exit_code = script.tick(core, phase);
        }
    }

    /// The finished script's exit code.
    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }
}

/// Eternal: a written screenshot scaled down to at most `width` pixels wide,
/// in place.
fn shrink_screenshot(path: &std::path::Path, width: u32) -> Result<(), String> {
    let image = image::open(path).map_err(|e| e.to_string())?;
    if image.width() <= width {
        return Ok(());
    }
    let height = (image.height() as u64 * width as u64 / image.width() as u64).max(1) as u32;
    image
        .resize(width, height, image::imageops::FilterType::Triangle)
        .save(path)
        .map_err(|e| e.to_string())
}
